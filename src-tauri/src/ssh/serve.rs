//! Phase 1: ensure `tailscale serve` is running on the remote host.
//!
//! Invoked from `bind_connect_auth` (engine.rs) after authentication + host-key
//! pinning, while the tunnel is still `Connecting` and the session is
//! exclusively owned. When `ForwardConfig::start_tailscale_serve` is set, this
//! module execs `tailscale serve status --json` over a fresh SSH channel; if an
//! existing serve already proxies to `http://127.0.0.1:<remote_port>` it is
//! adopted untouched, otherwise `tailscale serve --bg
//! --https=<remote_port> http://127.0.0.1:<remote_port>` is started (serving
//! on the agent's own port so several agents can share one host).
//! Disconnect never stops the serve
//! (deliberate phase-1 behaviour — phone access persists).
//!
//! Remote output is untrusted data: it is capped, never logged beyond a short
//! truncated hint, and only a JSON `"Proxy"` URL's port (or a plain-text
//! substring fallback) decides coverage. Commands carry no secrets.

use std::time::Duration;

use russh::ChannelMsg;
use tokio::time::timeout;

use crate::error::AppError;
use crate::ssh::client::Session;
use crate::state::models::ForwardConfig;

/// Whole exec (channel open + command + drain) bound.
const EXEC_TIMEOUT: Duration = Duration::from_secs(10);
/// Cap per stream (stdout / stderr).
const MAX_OUTPUT: usize = 64 * 1024;
/// Truncated hint length for error messages.
const HINT_LEN: usize = 200;

/// What ensuring the serve did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnsureOutcome {
    /// A serve already proxying to the remote port was found and left untouched.
    AlreadyServing,
    /// A new serve was started.
    Started,
}

/// Outcome of a successful ensure: what happened plus the display authority
/// (`<node>` or `<node>:<port>`) for the serve URL `https://<authority>`.
pub struct EnsureResult {
    pub outcome: EnsureOutcome,
    pub authority: Option<String>,
}

struct ExecOutput {
    stdout: String,
    stderr: String,
    exit_status: Option<u32>,
    /// Terse description of how the channel ended ("eof", "close", …) —
    /// diagnostics only; some sshd/shell pairs never send an exit-status.
    end: &'static str,
    exit_signal: bool,
}

struct ExecOutputBytes {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    exit_status: Option<u32>,
    end: &'static str,
    exit_signal: bool,
}

/// Ensure `tailscale serve` forwards https :<remote_port> →
/// http://127.0.0.1:<remote_port> on the remote host. Serving on the agent's
/// own port keeps the URL distinct when several agents share one host.
/// Adopt-if-running (any serve port proxying to our remote port), never
/// overwrite another handler.
///
/// Errors: missing `tailscale` binary → [`AppError::InvalidInput`] (fatal —
/// parks the tunnel with a clear message); any other failure →
/// [`AppError::Connection`] (transient — retried, then parked).
pub(crate) async fn ensure_tailscale_serve(
    session: &Session,
    cfg: &ForwardConfig,
) -> Result<EnsureResult, AppError> {
    // Step 1: status probe. Some sshd/shell pairs close the channel without
    // an exit-status, so a *covered* status output is accepted regardless;
    // a missing binary is still recognised from the output text.
    let status = exec_command(session, "tailscale serve status --json", cfg).await?;
    if serve_status_covers(&status.stdout, cfg.remote_port) {
        return Ok(EnsureResult {
            outcome: EnsureOutcome::AlreadyServing,
            authority: serve_authority(&status.stdout, cfg.remote_port, fallback_node_name(cfg)),
        });
    }
    if status.is_missing_binary() {
        return Err(missing_binary_error(cfg));
    }
    if is_access_denied(&status.stdout, &status.stderr) {
        return Err(access_denied_error(cfg));
    }
    match status.exit_status {
        Some(0) => { /* status ran fine but does not cover our port — start below */ }
        Some(code) => {
            return Err(AppError::Connection(format!(
                "tailscale serve status failed on {} (exit {code}): {}",
                cfg.ssh_host,
                hint(&status.stderr, &status.stdout)
            )));
        }
        None => {
            // No exit status: trust the output we got. Non-empty output that
            // is not ours to serve → fall through to the start attempt;
            // empty output means the exec itself failed — say so, with the
            // host's words, instead of a bare "no exit status".
            if status.stdout.trim().is_empty() && status.stderr.trim().is_empty() {
                let how = if status.exit_signal {
                    "the host killed the command"
                } else {
                    "the channel closed without an exit status or output"
                };
                return Err(AppError::Connection(format!(
                    "tailscale serve status on {} produced no output ({how})",
                    cfg.ssh_host
                )));
            }
        }
    }

    // Step 2: start the serve in the background.
    let start_cmd = build_start_command(cfg.remote_port);
    let start = exec_command(session, &start_cmd, cfg).await?;
    if start.is_missing_binary() {
        return Err(missing_binary_error(cfg));
    }
    if is_access_denied(&start.stdout, &start.stderr) {
        return Err(access_denied_error(cfg));
    }
    match start.exit_status {
        Some(0) => Ok(EnsureResult {
            outcome: EnsureOutcome::Started,
            authority: serve_url_host(&start.stdout)
                .or_else(|| fallback_node_name(cfg))
                .map(|node| {
                    if cfg.remote_port == 443 {
                        node
                    } else {
                        format!("{node}:{}", cfg.remote_port)
                    }
                }),
        }),
        Some(code) => Err(AppError::Connection(format!(
            "tailscale serve failed on {} (exit {code}): {}",
            cfg.ssh_host,
            hint(&start.stderr, &start.stdout)
        ))),
        None => {
            // No exit status but the host spoke: if it printed anything other
            // than an error, treat that as success — a follow-up status probe
            // on the next reconnect verifies for real. Empty output after a
            // kill is a genuine failure.
            if start.exit_signal && start.stdout.trim().is_empty() && start.stderr.trim().is_empty()
            {
                return Err(AppError::Connection(format!(
                    "tailscale serve on {} was killed by the host (no output)",
                    cfg.ssh_host
                )));
            }
            if start.stderr.trim().is_empty() && !start.stdout.trim().is_empty() {
                Ok(EnsureResult {
                    outcome: EnsureOutcome::Started,
                    authority: serve_url_host(&start.stdout)
                        .or_else(|| fallback_node_name(cfg))
                        .map(|node| {
                            if cfg.remote_port == 443 {
                                node
                            } else {
                                format!("{node}:{}", cfg.remote_port)
                            }
                        }),
                })
            } else if start.stdout.trim().is_empty() && start.stderr.trim().is_empty() {
                Err(AppError::Connection(format!(
                    "tailscale serve on {} produced no exit status or output (channel ended: {})",
                    cfg.ssh_host, start.end
                )))
            } else {
                Err(AppError::Connection(format!(
                    "tailscale serve failed on {}: {}",
                    cfg.ssh_host,
                    hint(&start.stderr, &start.stdout)
                )))
            }
        }
    }
}

/// Serve URL for display from the persisted authority (`<node>` or
/// `<node>:<port>`); 443 is the implied default and is elided.
pub(crate) fn serve_url(authority: &str) -> String {
    let authority = authority.trim_matches(['[', ']']);
    match authority.rsplit_once(':') {
        Some((node, "443")) if !node.is_empty() => format!("https://{node}"),
        _ => format!("https://{authority}"),
    }
}

/// Fallback node name when the host's own output gave none: the SSH host if
/// it looks like a DNS name, else `None` (IPs/bastions prove nothing).
fn fallback_node_name(cfg: &ForwardConfig) -> Option<String> {
    let host = cfg.ssh_host.trim();
    if host.is_empty()
        || host.contains(char::is_whitespace)
        || host.parse::<std::net::IpAddr>().is_ok()
    {
        None
    } else {
        Some(host.to_string())
    }
}

/// Display authority for a forward's serve: the `Web` endpoint serving
/// `remote_port` (`"<node>:<port>"`) when adopted, else `"<node>:<port>"`
/// derived from the fallback node name and this forward's own port.
pub(crate) fn serve_authority(
    status_output: &str,
    remote_port: u16,
    fallback: Option<String>,
) -> Option<String> {
    serve_endpoint(status_output, remote_port).or_else(|| {
        fallback.map(|node| {
            if remote_port == 443 {
                node
            } else {
                format!("{node}:{remote_port}")
            }
        })
    })
}

/// Host of the first `https://…` URL in a start command's output
/// (`https://aspereo-gpu.mastodon-moth.ts.net:44393/` → node name).
fn serve_url_host(output: &str) -> Option<String> {
    let start = output.find("https://")? + "https://".len();
    let rest = &output[start..];
    let authority = rest.split(|c: char| c == '/' || c.is_whitespace()).next()?;
    let host = authority.rsplit_once(':').map_or(authority, |(h, _)| h);
    let host = host.trim_matches(['[', ']']);
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

/// The exact start command: serve listens on the agent's own port so several
/// agents can share one host — `tailscale serve --bg --https=<port>
/// http://127.0.0.1:<port>`.
pub(crate) fn build_start_command(remote_port: u16) -> String {
    format!("tailscale serve --bg --https={remote_port} http://127.0.0.1:{remote_port}")
}

/// Whether a `tailscale serve status --json` payload already serves THIS
/// forward: some `Web` endpoint whose serve port == `remote_port` AND whose
/// handler proxies to `127.0.0.1:<remote_port>`.
///
/// Expected shape:
/// `{"Web": {"<host>:43080": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:43080"}}}}}`
/// If the JSON does not parse, falls back to a raw-text search for
/// `127.0.0.1:<port>` (the proxy target alone — see the tests for the
/// accepted false-positive shape).
pub(crate) fn serve_status_covers(status_output: &str, remote_port: u16) -> bool {
    serve_endpoint(status_output, remote_port).is_some()
}

/// The `Web` endpoint (`"<node>:<port>"`) serving `remote_port` on both
/// sides, if present.
pub(crate) fn serve_endpoint(status_output: &str, remote_port: u16) -> Option<String> {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(status_output) {
        if let Some(web) = value.get("Web").and_then(|w| w.as_object()) {
            for (endpoint, config) in web {
                let Some((_, port_str)) = endpoint.rsplit_once(':') else {
                    continue;
                };
                if port_str.parse::<u16>().ok() != Some(remote_port) {
                    continue;
                }
                if proxy_port_matches(config, remote_port) {
                    return Some(endpoint.clone());
                }
            }
            return None;
        }
    }
    // Unparseable (or no Web section): plain-text fallback on the proxy
    // target. Weaker (ignores the serve port) but only used when JSON fails.
    let needle_ip = format!("127.0.0.1:{remote_port}");
    let needle_local = format!("localhost:{remote_port}");
    if status_output.contains(&needle_ip) || status_output.contains(&needle_local) {
        Some(format!(":{remote_port}"))
    } else {
        None
    }
}

/// Walk the parsed JSON looking for any `{"Proxy": "<url>"}` whose URL port
/// equals `remote_port`.
fn proxy_port_matches(value: &serde_json::Value, remote_port: u16) -> bool {
    match value {
        serde_json::Value::Object(map) => {
            for (key, val) in map {
                if key == "Proxy" {
                    if let serde_json::Value::String(url) = val {
                        if url_port(url) == Some(remote_port) {
                            return true;
                        }
                    }
                }
                if proxy_port_matches(val, remote_port) {
                    return true;
                }
            }
            false
        }
        serde_json::Value::Array(items) => items.iter().any(|v| proxy_port_matches(v, remote_port)),
        _ => false,
    }
}

/// Port of a proxy URL (`http://127.0.0.1:3000`, `http://localhost:3000`, …).
/// Parsed manually (no URL dep): strip scheme, take authority up to `/`, then
/// the digits after the last `:` (bracketed IPv6 has the port after `]`).
fn url_port(url: &str) -> Option<u16> {
    let authority = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("");
    let port_str = if let Some(end) = authority.find(']') {
        authority[end..].strip_prefix("]:")?
    } else {
        authority.rsplit(':').next()?
    };
    port_str.trim().parse::<u16>().ok()
}

fn missing_binary_error(cfg: &ForwardConfig) -> AppError {
    AppError::InvalidInput(format!(
        "tailscale CLI not found on {} — cannot start serve",
        cfg.ssh_host
    ))
}

fn is_missing_binary(exit_code: Option<u32>, stdout: &str, stderr: &str) -> bool {
    if exit_code == Some(127) {
        return true;
    }
    let haystack = format!("{stdout}\n{stderr}").to_lowercase();
    haystack.contains("executable file not found")
        || haystack.contains("command not found")
        || haystack.contains("no such file")
}

impl ExecOutput {
    /// Exit 127, or the host's own "not found" words in whatever it printed.
    fn is_missing_binary(&self) -> bool {
        is_missing_binary(self.exit_status, &self.stdout, &self.stderr)
    }
}

/// Operator-permission failure: the SSH user may read `serve status` but is
/// not a Tailscale operator, so the daemon refuses config changes.
fn is_access_denied(stdout: &str, stderr: &str) -> bool {
    let haystack = format!("{stdout}\n{stderr}").to_lowercase();
    haystack.contains("access denied") || haystack.contains("serve config denied")
}

fn access_denied_error(cfg: &ForwardConfig) -> AppError {
    AppError::InvalidInput(format!(
        "tailscale serve denied for user '{}' on {} — run once: sudo tailscale set --operator={}",
        cfg.ssh_username, cfg.ssh_host, cfg.ssh_username
    ))
}

/// Short one-line hint from (preferably) stderr, truncated — remote output is
/// untrusted and must never flood logs or the tunnel's error string.
fn hint(stderr: &str, stdout: &str) -> String {
    let raw = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    let one_line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() > HINT_LEN {
        let truncated: String = one_line.chars().take(HINT_LEN).collect();
        format!("{truncated}…")
    } else if one_line.is_empty() {
        "(no output)".to_string()
    } else {
        one_line
    }
}

fn append_capped(buf: &mut Vec<u8>, data: &[u8]) {
    if buf.len() >= MAX_OUTPUT {
        return;
    }
    let room = MAX_OUTPUT - buf.len();
    let take = data.len().min(room);
    buf.extend_from_slice(&data[..take]);
}

/// Open a session channel, exec `command`, drain stdout/stderr (capped at
/// 64 KiB each) and the exit status — all bounded by [`EXEC_TIMEOUT`].
/// Logs the command name + exit status only.
async fn exec_command(
    session: &Session,
    command: &str,
    cfg: &ForwardConfig,
) -> Result<ExecOutput, AppError> {
    let command_name = command
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ");
    let run = async {
        let mut channel = session.channel_open_session().await.map_err(|e| {
            AppError::Connection(format!("open serve channel on {}: {e}", cfg.ssh_host))
        })?;
        channel
            .exec(true, command.as_bytes().to_vec())
            .await
            .map_err(|e| {
                AppError::Connection(format!("exec '{command_name}' on {}: {e}", cfg.ssh_host))
            })?;

        let mut stdout: Vec<u8> = Vec::new();
        let mut stderr: Vec<u8> = Vec::new();
        let mut exit_status: Option<u32> = None;
        let mut exit_signal = false;
        let mut end = "stream-ended";
        // Some servers send exit-status AFTER Eof, or never — never break on
        // Eof alone; drain to Close (or the overall timeout) so a late
        // exit-status still lands.
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => append_capped(&mut stdout, &data),
                // SSH ext 1 == stderr.
                ChannelMsg::ExtendedData { data, ext: 1 } => append_capped(&mut stderr, &data),
                ChannelMsg::ExtendedData { data, .. } => append_capped(&mut stdout, &data),
                ChannelMsg::ExitStatus { exit_status: code } => exit_status = Some(code),
                ChannelMsg::ExitSignal { .. } => exit_signal = true,
                ChannelMsg::Eof => {
                    end = "eof";
                    // Keep draining: Close/exit-status may still follow.
                }
                ChannelMsg::Close => {
                    end = "close";
                    break;
                }
                _ => {}
            }
        }
        let _ = channel.close().await;
        Ok::<ExecOutputBytes, AppError>(ExecOutputBytes {
            stdout,
            stderr,
            exit_status,
            end,
            exit_signal,
        })
    };

    let result = timeout(EXEC_TIMEOUT, run).await;
    match result {
        Ok(Ok(out)) => {
            tracing::debug!(
                tunnel = %cfg.id,
                host = %cfg.ssh_host,
                command = %command_name,
                exit_status = ?out.exit_status,
                end = %out.end,
                stdout_len = out.stdout.len(),
                stderr_len = out.stderr.len(),
                "tailscale serve exec done"
            );
            Ok(ExecOutput {
                stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                exit_status: out.exit_status,
                end: out.end,
                exit_signal: out.exit_signal,
            })
        }
        Ok(Err(e)) => Err(e),
        Err(_) => Err(AppError::Connection(format!(
            "tailscale command '{command_name}' on {} timed out after {}s",
            cfg.ssh_host,
            EXEC_TIMEOUT.as_secs()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_with_matching_ports_covers() {
        // Serve port == agent port (the multi-agent layout).
        let status = r#"{"Web": {"myhost.ts.net:3000": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:3000"}}}}}"#;
        assert!(serve_status_covers(status, 3000));
        assert_eq!(
            serve_endpoint(status, 3000).as_deref(),
            Some("myhost.ts.net:3000")
        );
    }

    #[test]
    fn legacy_443_handler_does_not_cover() {
        // Pre-fix servers used :443 for every agent; that no longer counts,
        // so ensure starts this forward's own port instead of colliding.
        let status = r#"{"Web": {"myhost.ts.net:443": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:3000"}}}}}"#;
        assert!(!serve_status_covers(status, 3000));
    }

    #[test]
    fn other_agents_handler_does_not_cover() {
        let status = r#"{"Web": {"myhost.ts.net:9000": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:9000"}}}}}"#;
        assert!(!serve_status_covers(status, 3000));
    }

    #[test]
    fn malformed_json_with_loopback_port_falls_back_to_text() {
        let status = "not json at all {\"Proxy\": \"http://127.0.0.1:3000\"";
        assert!(serve_status_covers(status, 3000));
        assert!(serve_status_covers("serving localhost:3000 now", 3000));
    }

    #[test]
    fn empty_output_does_not_cover() {
        assert!(!serve_status_covers("", 3000));
        assert!(!serve_status_covers("  \n", 3000));
    }

    #[test]
    fn build_start_command_is_exact() {
        assert_eq!(
            build_start_command(3000),
            "tailscale serve --bg --https=3000 http://127.0.0.1:3000"
        );
    }

    fn exec(stdout: &str, stderr: &str, exit_status: Option<u32>) -> ExecOutput {
        ExecOutput {
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            exit_status,
            end: "close",
            exit_signal: false,
        }
    }

    #[test]
    fn status_without_exit_status_but_with_our_proxy_is_adopted() {
        // aspereo-gpu-style channel: output arrives, no exit-status ever.
        let out = exec(
            r#"{"Web":{"h.ts.net:43080":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:43080"}}}}}"#,
            "",
            None,
        );
        assert!(serve_status_covers(&out.stdout, 43080));
        assert!(!out.is_missing_binary());
    }

    #[test]
    fn access_denied_detected_from_serve_output() {
        let denied = "sending serve config: Access denied: serve config denied\n\
                      Use 'sudo tailscale serve --bg ...'";
        assert!(is_access_denied("", denied));
        assert!(is_access_denied("access denied", ""));
        assert!(!is_access_denied("", "permission denied for sudo"));
        assert!(!is_access_denied("", "serve started"));
    }

    #[test]
    fn authority_extracted_from_status_and_start_output() {
        // Real `serve status --json` Web shape (agent served on its own port).
        let status = r#"{"Web":{"aspereo-gpu.mastodon-moth.ts.net:43080":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:43080"}}}}}"#;
        assert_eq!(
            serve_authority(status, 43080, None).as_deref(),
            Some("aspereo-gpu.mastodon-moth.ts.net:43080")
        );
        // Fallback authority derives the port from the forward itself.
        assert_eq!(
            serve_authority("{}", 43080, Some("h.ts.net".into())).as_deref(),
            Some("h.ts.net:43080")
        );
        assert_eq!(
            serve_authority("{}", 443, Some("h.ts.net".into())).as_deref(),
            Some("h.ts.net")
        );
        // Start-command stdout prints the URL with its port.
        let started = "Available within your tailnet:\n\nhttps://aspereo-gpu.mastodon-moth.ts.net:43080/\n|-- proxy http://127.0.0.1:43080\n";
        assert_eq!(
            serve_url_host(started).as_deref(),
            Some("aspereo-gpu.mastodon-moth.ts.net")
        );
        // Display URL elides only the default 443.
        assert_eq!(
            serve_url("aspereo-gpu.mastodon-moth.ts.net:43080"),
            "https://aspereo-gpu.mastodon-moth.ts.net:43080"
        );
        assert_eq!(serve_url("h.ts.net:443"), "https://h.ts.net");
        assert_eq!(serve_url("h.ts.net"), "https://h.ts.net");
    }

    #[test]
    fn missing_binary_detected_from_output_without_exit_status() {
        let out = exec("", "bash: tailscale: command not found", None);
        assert!(out.is_missing_binary());
        let out2 = exec(
            "exec: \"tailscale\": executable file not found in $PATH",
            "",
            None,
        );
        assert!(out2.is_missing_binary());
        let out3 = exec("", "permission denied", None);
        assert!(!out3.is_missing_binary());
    }
}
