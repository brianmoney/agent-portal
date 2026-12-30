//! Agent launcher service functions — the one implementation behind the
//! `agents` Tauri commands (PLAN.md §4, M1).
//!
//! Tauri-free on purpose: the same functions can back the future Android app
//! (which reuses the Rust core). All agent state lives in `AppState` and the
//! persisted config document; this module only validates, probes and drives the
//! existing tunnel engine for forward-backed agents.
//!
//! Security: an agent's stored URL is its base URL only (loopback with its
//! local port, or an agent's tailnet host). A token or sign-in link is never
//! accepted into the config (PLAN.md §3.5) — those are pasted in the canvas at
//! runtime. Nothing here logs a URL with a query.

use std::time::Duration;

use url::Url;
use uuid::Uuid;

use crate::error::AppError;
use crate::ssh::engine;
use crate::state::models::{
    AgentActivityStatus, AgentActivityView, AgentConfig, AgentInput, AgentKind, AgentLaunch,
    AgentStatus, ForwardConfig, ForwardStatus,
};
use crate::state::AppState;

/// How long a launch waits for its tunnel to reach `connected` / `error`.
const TUNNEL_WAIT: Duration = Duration::from_secs(15);

/// Health probe timeout (connect + answer). Loopback agents answer instantly.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Shorter timeout for the passive sidebar activity sampler (2 s) so a poll
/// never waits long on a dead direct URL.
const ACTIVITY_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Normalise and validate a stored agent URL (PLAN.md §4.1):
/// - a missing scheme defaults to `http://`;
/// - a loopback host MUST include its local port (`127.0.0.1:<port>`); `localhost`
///   is normalised to `127.0.0.1` so the agent session stays on one origin
///   (cookies are origin-scoped, PLAN.md §3);
/// - a non-loopback host (an agent's tailnet host, e.g. one used in its ohmydsh
///   phone-pair `https://<tailnet-host>/app/pair#<code>` link) is accepted as a
///   saved base URL; HTTPS uses the default 443 port then;
/// - no embedded credentials, no query, no fragment: a token or pairing link is
///   a secret and is never persisted (PLAN.md §3.5).
pub(crate) fn normalize_url(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "enter the agent's base URL, e.g. http://127.0.0.1:43080/".into(),
        ));
    }
    let mut trimmed = match (trimmed.find("https://"), trimmed.find("http://")) {
        (Some(i), Some(j)) if i.min(j) > 0 => &trimmed[i.min(j)..],
        (Some(i), None) if i > 0 => &trimmed[i..],
        (None, Some(j)) if j > 0 => &trimmed[j..],
        _ => trimmed,
    };
    if let Some(end) = trimmed.find(|c: char| c.is_whitespace()) {
        let cut = &trimmed[..end];
        trimmed = cut.trim_end_matches([',', '.', ';', '"', '\'', ')', ']']);
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let mut parsed = Url::parse(&with_scheme)
        .map_err(|e| AppError::InvalidInput(format!("invalid agent URL '{raw}': {e}")))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(AppError::InvalidInput(format!(
                "unsupported URL scheme '{other}': agent URLs must be http(s)"
            )))
        }
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::InvalidInput(
            "agent URL must not embed credentials".into(),
        ));
    }
    // Tailnet (Tailscale Serve) hosts are TLS-only: a plaintext http:// base
    // provokes Serve's "400 Client sent an HTTP request to an HTTPS server"
    // on every probe/open. Upgrade http→https for `*.ts.net` hosts (covers
    // pairing links copied from a loopback `dsh web` line with the host
    // swapped, and hand-edited configs). Mirrors `splitAgentUrl` in
    // src/lib/agentUrl.ts.
    if parsed.scheme() == "http"
        && parsed
            .host_str()
            .map(|h| h.to_ascii_lowercase().ends_with(".ts.net"))
            .unwrap_or(false)
    {
        let _ = parsed.set_scheme("https");
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::InvalidInput("agent URL has no host".into()))?
        .to_string();
    match host.as_str() {
        "localhost" => {
            parsed
                .set_host(Some("127.0.0.1"))
                .map_err(|_| AppError::InvalidInput("could not normalise localhost".into()))?;
        }
        "127.0.0.1" | "::1" | "[::1]" => {
            if parsed.port().is_none() {
                return Err(AppError::InvalidInput(
                    "loopback agent URL must include its local port, e.g. http://127.0.0.1:43080/"
                        .into(),
                ));
            }
        }
        _ => {
            // An explicit non-loopback base URL (e.g. an agent's tailnet host).
            if parsed.port().is_none() && parsed.scheme() == "http" {
                return Err(AppError::InvalidInput(
                    "non-HTTPS agent URL must include its port, e.g. http://<host>:43080/".into(),
                ));
            }
        }
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(AppError::InvalidInput(
            "agent URL must be the base URL without a token or query: a launch / pairing URL is pasted in the canvas, never saved to the config".into(),
        ));
    }
    Ok(parsed.to_string())
}

/// `healthPath` is an absolute path on the agent's origin (`/` by default).
pub(crate) fn normalize_health_path(raw: &str) -> Result<String, AppError> {
    let path = raw.trim();
    let path = if path.is_empty() { "/" } else { path };
    if !path.starts_with('/') {
        return Err(AppError::InvalidInput(
            "health path must start with '/', e.g. /".into(),
        ));
    }
    if path.len() > 200
        || path
            .chars()
            .any(|c| c.is_whitespace() || c == '?' || c == '#')
    {
        return Err(AppError::InvalidInput(
            "health path must be a path only (no spaces, query or fragment)".into(),
        ));
    }
    Ok(path.to_string())
}

pub(crate) fn normalize_name(raw: &str) -> Result<String, AppError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(AppError::InvalidInput("agent name is required".into()));
    }
    if name.chars().count() > 80 {
        return Err(AppError::InvalidInput(
            "agent name must be at most 80 characters".into(),
        ));
    }
    Ok(name.to_string())
}

fn name_in_use(agents: &[AgentConfig], name: &str, except_id: Option<&str>) -> bool {
    agents
        .iter()
        .any(|a| Some(a.id.as_str()) != except_id && a.name.eq_ignore_ascii_case(name))
}

fn is_loopback_host(host: Option<&str>) -> bool {
    matches!(host, Some("127.0.0.1" | "localhost" | "::1" | "[::1]"))
}

fn is_listener_bind_address(bind: &str) -> bool {
    matches!(bind, "127.0.0.1" | "0.0.0.0" | "::" | "[::]")
}

/// Whether `parsed` points at `forward`'s loopback listener: loopback host, the
/// forward's local port, and a bind address reachable at 127.0.0.1. Pure — the
/// same rules as [`check_forward_listener`], shared with backup import planning
/// so a restored agent reference follows the identical compatibility contract.
pub(crate) fn forward_listener_matches(parsed: &Url, forward: &ForwardConfig) -> bool {
    is_loopback_host(parsed.host_str())
        && parsed.port().unwrap_or(0) == forward.local_port
        && is_listener_bind_address(&forward.local_bind_address)
}

/// A forward-backed agent must point at that forward's loopback listener, or
/// the canvas would load an unrelated port.
fn check_forward_listener(
    state: &AppState,
    parsed: &Url,
    forward_id: Option<&str>,
) -> Result<(), AppError> {
    let Some(id) = forward_id else {
        return Ok(());
    };
    let forward = state
        .get_config(id)
        .ok_or_else(|| AppError::NotFound(format!("forward {id}")))?;
    if !is_loopback_host(parsed.host_str()) {
        return Err(AppError::InvalidInput(format!(
            "a forward-backed agent must use that forward's loopback listener, e.g. http://127.0.0.1:{}/ — leave the tunnel forward unset for a direct tailnet-host URL",
            forward.local_port
        )));
    }
    let port = parsed.port().unwrap_or(0);
    if port != forward.local_port {
        return Err(AppError::InvalidInput(format!(
            "the agent URL port {port} does not match forward '{}' local port {} (use http://127.0.0.1:{}/)",
            forward.name, forward.local_port, forward.local_port
        )));
    }
    let bind = forward.local_bind_address.as_str();
    if !is_listener_bind_address(bind) {
        return Err(AppError::InvalidInput(format!(
            "forward '{}' listens on {bind}, so it is not reachable at 127.0.0.1; bind it to 127.0.0.1 or 0.0.0.0",
            forward.name
        )));
    }
    Ok(())
}

fn validate_input(
    state: &AppState,
    input: AgentInput,
    except_id: Option<&str>,
) -> Result<AgentInput, AppError> {
    let name = normalize_name(&input.name)?;
    if name_in_use(&state.agents_snapshot(), &name, except_id) {
        return Err(AppError::InvalidInput(format!(
            "an agent named '{name}' already exists"
        )));
    }
    let url = normalize_url(&input.url)?;
    let parsed =
        Url::parse(&url).map_err(|e| AppError::InvalidInput(format!("invalid agent URL: {e}")))?;
    let health_path = normalize_health_path(&input.health_path)?;
    check_forward_listener(state, &parsed, input.forward_id.as_deref())?;

    // Groups are shared with connections/forwards. Choosing a forward with a
    // group makes the agent inherit it unless a group was given explicitly;
    // `Some("")` is an explicit move to Ungrouped.
    let group_id = match input.group_id.as_deref().map(str::trim) {
        Some("") => None,
        Some(gid) => {
            if !state.groups_snapshot().iter().any(|g| g.id == gid) {
                return Err(AppError::NotFound(format!("group {gid}")));
            }
            Some(gid.to_string())
        }
        None => match input.forward_id.as_deref() {
            Some(id) => state.get_config(id).and_then(|f| f.group_id),
            None => None,
        },
    };

    Ok(AgentInput {
        name,
        kind: input.kind,
        group_id,
        forward_id: input.forward_id,
        url,
        health_path,
    })
}

fn config_from_input(id: String, input: AgentInput) -> AgentConfig {
    AgentConfig {
        id,
        name: input.name,
        kind: input.kind,
        group_id: input.group_id,
        forward_id: input.forward_id,
        url: input.url,
        health_path: input.health_path,
    }
}

// --- CRUD ---

/// Append a new agent and persist it (fresh uuid v4).
pub async fn create(
    state: &std::sync::Arc<AppState>,
    input: AgentInput,
) -> Result<AgentConfig, AppError> {
    let _guard = state.lock_agents().await;
    let input = validate_input(state, input, None)?;
    let config = config_from_input(Uuid::new_v4().to_string(), input);
    state.upsert_agent(config.clone());
    state.persist_agents().await?;
    state.emit_agents_changed();
    Ok(config)
}

/// Edit an existing agent, preserving its id.
pub async fn update(
    state: &std::sync::Arc<AppState>,
    id: String,
    input: AgentInput,
) -> Result<AgentConfig, AppError> {
    let _guard = state.lock_agents().await;
    if state.get_agent(&id).is_none() {
        return Err(AppError::NotFound(format!("agent {id}")));
    }
    let input = validate_input(state, input, Some(&id))?;
    let config = config_from_input(id, input);
    state.upsert_agent(config.clone());
    state.persist_agents().await?;
    state.emit_agents_changed();
    Ok(config)
}

/// Delete an agent and persist the change. An open canvas is left to the
/// frontend to close; the agent config alone owns nothing live.
pub async fn delete(state: &std::sync::Arc<AppState>, id: &str) -> Result<(), AppError> {
    let _guard = state.lock_agents().await;
    if state.remove_agent(id) {
        state.persist_agents().await?;
        state.emit_agents_changed();
    }
    Ok(())
}

/// Move an agent into a folder (or `None` = ungrouped), persisting the change.
/// `Some("")` means Ungrouped, like the create/update form sentinel. The moved
/// agent goes to the END of the list so it sorts last within its new folder.
/// No name/URL revalidation — this only changes folder membership.
pub async fn assign_group(
    state: &std::sync::Arc<AppState>,
    agent_id: String,
    group_id: Option<String>,
) -> Result<(), AppError> {
    let _guard = state.lock_agents().await;
    let mut agents = state.agents_snapshot();
    let index = agents
        .iter()
        .position(|a| a.id == agent_id)
        .ok_or_else(|| AppError::NotFound(format!("agent {agent_id}")))?;

    let group_id = group_id.filter(|gid| !gid.is_empty());
    // Reject an unknown target group so an agent never points at a dead folder.
    if let Some(gid) = &group_id {
        if !state.groups_snapshot().iter().any(|g| &g.id == gid) {
            return Err(AppError::NotFound(format!("group {gid}")));
        }
    }

    let mut agent = agents.remove(index);
    agent.group_id = group_id;
    agents.push(agent);
    state.replace_agents(agents);
    state.persist_agents().await?;
    state.emit_agents_changed();
    Ok(())
}

/// Set the agent display order to `ordered_ids`. Any live ids not present in
/// the list are appended in their existing relative order (defensive against a
/// stale/partial reorder request), and unknown ids are ignored — the same
/// contract as `ops::forwards::reorder`.
pub async fn reorder(
    state: &std::sync::Arc<AppState>,
    ordered_ids: &[String],
) -> Result<(), AppError> {
    let _guard = state.lock_agents().await;
    let reordered = reorder_agents(state.agents_snapshot(), ordered_ids);
    state.replace_agents(reordered);
    state.persist_agents().await?;
    state.emit_agents_changed();
    Ok(())
}

/// Reorder `current` to match `ordered_ids`: known ids first in requested
/// order, then any agent the request omitted in its existing relative order
/// (never drop an agent), ignoring ids not in `current`. Pure — unit-testable.
fn reorder_agents(current: Vec<AgentConfig>, ordered_ids: &[String]) -> Vec<AgentConfig> {
    let mut reordered: Vec<AgentConfig> = Vec::with_capacity(current.len());
    for id in ordered_ids {
        if let Some(agent) = current.iter().find(|a| &a.id == id) {
            reordered.push(agent.clone());
        }
    }
    for agent in &current {
        if !ordered_ids.contains(&agent.id) {
            reordered.push(agent.clone());
        }
    }
    reordered
}

// --- Launch orchestration (PLAN.md §4.2) ---

struct TunnelWait {
    status: ForwardStatus,
    error: Option<String>,
}

fn tunnel_error_message(state: &AppState, forward_id: &str) -> String {
    let runtime = state.registry.runtime(forward_id);
    let message = runtime
        .as_ref()
        .and_then(|r| r.last_error.clone())
        .unwrap_or_else(|| "the tunnel failed to connect".into());
    match runtime.and_then(|r| r.host_key_mismatch) {
        Some(_) => format!("{message} (the server's host key changed; verify it in Connections)"),
        None => message,
    }
}

/// Bring a forward up and wait for a terminal status (`connected` or `error`),
/// bounded by `timeout` (PLAN.md §4.2 step 1).
async fn ensure_tunnel(
    state: &std::sync::Arc<AppState>,
    forward: &ForwardConfig,
    timeout: Duration,
) -> TunnelWait {
    let id = forward.id.as_str();
    match state.registry.current_status(id) {
        Some(ForwardStatus::Connected) => {
            return TunnelWait {
                status: ForwardStatus::Connected,
                error: None,
            }
        }
        Some(ForwardStatus::Error) => {
            if let Err(e) = engine::retry_forward(state, id).await {
                return TunnelWait {
                    status: ForwardStatus::Error,
                    error: Some(e.to_string()),
                };
            }
        }
        Some(ForwardStatus::Disconnecting) => {}
        Some(ForwardStatus::Connecting) => {}
        Some(ForwardStatus::Disconnected) | None => {
            if let Err(e) = engine::connect_forward(state, id).await {
                let status = state
                    .registry
                    .current_status(id)
                    .unwrap_or(ForwardStatus::Disconnected);
                return TunnelWait {
                    status,
                    error: Some(e.to_string()),
                };
            }
        }
    }

    let Some(mut status_rx) = state.registry.subscribe_status(id) else {
        let status = state
            .registry
            .current_status(id)
            .unwrap_or(ForwardStatus::Disconnected);
        return TunnelWait {
            status,
            error: Some(format!("tunnel '{}' did not start", forward.name)),
        };
    };

    let wait = async {
        loop {
            let current = *status_rx.borrow_and_update();
            match current {
                ForwardStatus::Connected | ForwardStatus::Error => return current,
                ForwardStatus::Disconnected if !state.registry.contains(id) => return current,
                _ => {}
            }
            if status_rx.changed().await.is_err() {
                return state
                    .registry
                    .current_status(id)
                    .unwrap_or(ForwardStatus::Disconnected);
            }
        }
    };

    match tokio::time::timeout(timeout, wait).await {
        Ok(ForwardStatus::Connected) => TunnelWait {
            status: ForwardStatus::Connected,
            error: None,
        },
        Ok(ForwardStatus::Error) => TunnelWait {
            status: ForwardStatus::Error,
            error: Some(tunnel_error_message(state, id)),
        },
        Ok(other) => TunnelWait {
            status: other,
            error: Some(format!(
                "tunnel '{}' is {}; it needs to be connected to launch this agent",
                forward.name,
                status_word(other)
            )),
        },
        Err(_) => {
            let status = state
                .registry
                .current_status(id)
                .unwrap_or(ForwardStatus::Disconnected);
            let detail = if status == ForwardStatus::Connecting {
                format!("still connecting after {} s", timeout.as_secs())
            } else {
                format!("did not connect within {} s", timeout.as_secs())
            };
            TunnelWait {
                status,
                error: Some(format!("tunnel '{}' {detail}", forward.name)),
            }
        }
    }
}

fn status_word(status: ForwardStatus) -> &'static str {
    match status {
        ForwardStatus::Disconnected => "disconnected",
        ForwardStatus::Connecting => "connecting",
        ForwardStatus::Connected => "connected",
        ForwardStatus::Disconnecting => "disconnecting",
        ForwardStatus::Error => "in error",
    }
}

/// Build the probe HTTP client.
///
/// A preconfigured rustls TLS config with the bundled Mozilla roots is
/// load-bearing on Android: reqwest's default TLS path uses
/// `rustls-platform-verifier`, which PANICS ("Expect
/// rustls-platform-verifier to be initialized") unless the app initializes it
/// via JNI + a Kotlin shim — nothing here does, so the default path kills the
/// probe task on every HTTPS (e.g. Tailscale Serve `*.ts.net`) request and
/// the launch hangs. (reqwest's `tls_certs_only` builder was tried first, but
/// it takes DER certs while `webpki-roots` exposes trust anchors; the
/// preconfigured-config path consumes the anchors directly.) Applied on all
/// platforms so behavior is identical everywhere.
fn probe_client(timeout: Duration) -> Result<reqwest::Client, String> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    // Explicit provider: `ClientConfig::builder()` resolves the *process*
    // default crypto provider, which panics when tree-wide feature
    // unification enables both `ring` and `aws-lc-rs` (ambiguous). Naming
    // the provider here sidesteps that entirely.
    let provider = std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("invalid TLS versions for the health probe: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    reqwest::Client::builder()
        .timeout(timeout)
        .connect_timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .tls_backend_preconfigured(tls)
        .build()
        .map_err(|e| e.to_string())
}

/// Probe `GET <origin><healthPath>` once (PLAN.md §4.2 step 2):
/// 2xx/3xx → ready; 401/403 → needs sign-in; anything else → unreachable.
async fn probe(base: &Url, health_path: &str) -> (AgentStatus, Option<u16>, Option<String>) {
    probe_with(base, health_path, PROBE_TIMEOUT).await
}

async fn probe_with(
    base: &Url,
    health_path: &str,
    timeout: Duration,
) -> (AgentStatus, Option<u16>, Option<String>) {
    let mut url = base.clone();
    url.set_path(health_path);
    url.set_query(None);
    url.set_fragment(None);

    let client = match probe_client(timeout) {
        Ok(c) => c,
        Err(e) => {
            return (
                AgentStatus::Unreachable,
                None,
                Some(format!("could not prepare the health probe: {e}")),
            )
        }
    };

    match client.get(url).send().await {
        Ok(resp) => {
            let code = resp.status().as_u16();
            if resp.status().is_success() || resp.status().is_redirection() {
                (AgentStatus::Ready, Some(code), None)
            } else if code == 401 || code == 403 {
                (AgentStatus::NeedsSignIn, Some(code), None)
            } else {
                (
                    AgentStatus::Unreachable,
                    Some(code),
                    Some(format!("the agent answered HTTP {code} at {health_path}")),
                )
            }
        }
        Err(e) => {
            let message = if e.is_timeout() {
                format!("the agent did not answer within {} s", timeout.as_secs())
            } else {
                format!("could not reach the agent at {health_path}: {e}")
            };
            (AgentStatus::Unreachable, None, Some(message))
        }
    }
}

/// Kind-aware refinement of a reachable agent's activity (sidebar dot):
/// asks the agent whether any session is running right now (`working`) or
/// a permission/form/question is pending (`waiting`). Any failure —
/// unsupported kind, auth, unexpected shape — returns `fallback`
/// unchanged, EXCEPT that a canvas watcher report still refines the dot:
/// the watcher's DOM observation is the signed-in truth, so a cookie-less
/// HTTP 401 must not erase it.
///
/// Two passive surfaces:
/// - **OpenCode** HTTP (`GET /api/session/active` + `/api/permission/request`
///   + `/api/form`, `{"data":…}` envelope). NOTE: verified live 2026-12-22
///     that `/api/*` returns **401** without the session cookie on the
///     deployed server (the earlier "cookie-less 200" no longer holds), so
///     this probe alone can never refine the dot there — the canvas watcher
///     below is now the primary signal for OpenCode too, with HTTP kept as
///     a secondary source when it does answer.
/// - **Canvas watcher** (DSH + OpenCode): the signed-in canvas runs an
///   injected DOM watcher (`canvas::activity_watcher_script`) that reports
///   working/waiting/idle back over IPC into [`AppState::canvas_activity`].
///   Here that report refines `ready` the same way — a `None` report
///   (canvas never opened) keeps the reachability fallback. The report is
///   only ever applied on top of `ready`, never the reverse, so a stale or
///   spoofed report can never flip a healthy agent red/yellow here either.
async fn refine_status(
    state: &std::sync::Arc<AppState>,
    agent_id: &str,
    base: &Url,
    kind: AgentKind,
    fallback: AgentActivityStatus,
) -> AgentActivityStatus {
    match kind {
        AgentKind::Web => return fallback,
        AgentKind::Dsh | AgentKind::Opencode => {}
    }
    // Canvas-watcher report (signed-in DOM truth). Takes precedence so a
    // cookie-less HTTP failure can never mask a live working/waiting state.
    let canvas_refined = match state.canvas_activity(agent_id) {
        Some(crate::state::models::CanvasActivity::Working) => Some(AgentActivityStatus::Working),
        Some(crate::state::models::CanvasActivity::Waiting) => Some(AgentActivityStatus::Waiting),
        _ => None,
    };
    if kind == AgentKind::Dsh {
        return canvas_refined.unwrap_or(fallback);
    }
    let client = match probe_client(ACTIVITY_PROBE_TIMEOUT) {
        Ok(c) => c,
        Err(_) => return canvas_refined.unwrap_or(fallback),
    };

    // Any running session beats a pending prompt: the agent is making
    // progress, so "working" is the truthful dot even while it also waits.
    let active = opencode_active_count(&client, base).await;
    let pending = opencode_pending_count(&client, base).await;
    if active.unwrap_or(0) > 0 {
        return AgentActivityStatus::Working;
    }
    if pending.unwrap_or(0) > 0 {
        return AgentActivityStatus::Waiting;
    }
    canvas_refined.unwrap_or(fallback)
}

/// Reduce an OpenCode status body to a count: the `{"data":…}` envelope
/// (2.3.2: `/api/session/active` is an object map keyed by session id,
/// `/api/permission/request` + `/api/form` are arrays). Missing envelope
/// or a non-container `data` is `None` so the caller keeps the reachable
/// fallback instead of guessing.
fn status_count(value: &serde_json::Value) -> Option<usize> {
    let data = value.get("data")?;
    if let Some(map) = data.as_object() {
        return Some(map.len());
    }
    if let Some(list) = data.as_array() {
        return Some(list.len());
    }
    None
}

/// GET one OpenCode status path and reduce its `{"data":…}` body via
/// [`status_count`]. `None` on any transport/auth/shape failure.
async fn opencode_status_count(client: &reqwest::Client, base: &Url, path: &str) -> Option<usize> {
    let mut url = base.clone();
    url.set_path(path);
    url.set_query(None);
    url.set_fragment(None);
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    // reqwest is built without the `json` feature (rustls only), so parse
    // the body text ourselves.
    let text = resp.text().await.ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    status_count(&value)
}

/// Running sessions right now (`GET /api/session/active`; sessions missing
/// from the map are idle). `None` keeps the reachable fallback.
async fn opencode_active_count(client: &reqwest::Client, base: &Url) -> Option<usize> {
    opencode_status_count(client, base, "/api/session/active").await
}

/// Total pending prompts across OpenCode's permission-request and form
/// lists. `None` when neither list reads back.
async fn opencode_pending_count(client: &reqwest::Client, base: &Url) -> Option<usize> {
    let pending = opencode_status_count(client, base, "/api/permission/request").await;
    let forms = opencode_status_count(client, base, "/api/form").await;
    match (pending, forms) {
        (Some(a), Some(b)) => Some(a + b),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Passive sidebar activity for every saved agent (PLAN.md §4.3): probes
/// connected-forward and direct agents concurrently with a short timeout, and
/// never connects/disconnects a tunnel or persists anything. Any HTTP answer
/// (2xx/3xx/401/403) counts as reachable `ready`; a 5xx / network failure is
/// `unreachable`; a forward that is down is `tunnelDown`.
pub async fn activity(state: &std::sync::Arc<AppState>) -> Vec<AgentActivityView> {
    let agents = state.agents_snapshot();
    let mut out: Vec<Option<AgentActivityView>> = (0..agents.len()).map(|_| None).collect();
    let mut probes = tokio::task::JoinSet::new();

    for (index, agent) in agents.iter().enumerate() {
        let normalized = match normalize_url(&agent.url) {
            Ok(url) => url,
            Err(e) => {
                out[index] = Some(AgentActivityView {
                    agent_id: agent.id.clone(),
                    status: AgentActivityStatus::Unreachable,
                    http_status: None,
                    error: Some(e.to_string()),
                });
                continue;
            }
        };
        let health_path = match normalize_health_path(&agent.health_path) {
            Ok(path) => path,
            Err(e) => {
                out[index] = Some(AgentActivityView {
                    agent_id: agent.id.clone(),
                    status: AgentActivityStatus::Unreachable,
                    http_status: None,
                    error: Some(e.to_string()),
                });
                continue;
            }
        };
        if let Some(forward_id) = agent.forward_id.as_deref() {
            let Some(forward) = state.get_config(forward_id) else {
                out[index] = Some(AgentActivityView {
                    agent_id: agent.id.clone(),
                    status: AgentActivityStatus::TunnelDown,
                    http_status: None,
                    error: Some(format!("forward '{forward_id}' no longer exists")),
                });
                continue;
            };
            match state.registry.current_status(forward_id) {
                Some(ForwardStatus::Connected) => {}
                Some(ForwardStatus::Connecting | ForwardStatus::Disconnecting) => {
                    out[index] = Some(AgentActivityView {
                        agent_id: agent.id.clone(),
                        status: AgentActivityStatus::Connecting,
                        http_status: None,
                        error: Some(format!("tunnel '{}' is connecting", forward.name)),
                    });
                    continue;
                }
                Some(ForwardStatus::Error) => {
                    out[index] = Some(AgentActivityView {
                        agent_id: agent.id.clone(),
                        status: AgentActivityStatus::Unreachable,
                        http_status: None,
                        error: Some(tunnel_error_message(state, forward_id)),
                    });
                    continue;
                }
                Some(ForwardStatus::Disconnected) | None => {
                    out[index] = Some(AgentActivityView {
                        agent_id: agent.id.clone(),
                        status: AgentActivityStatus::TunnelDown,
                        http_status: None,
                        error: Some(format!(
                            "tunnel '{}' is disconnected; open the agent to connect it",
                            forward.name
                        )),
                    });
                    continue;
                }
            }
        }
        let base = match Url::parse(&normalized) {
            Ok(base) => base,
            Err(e) => {
                out[index] = Some(AgentActivityView {
                    agent_id: agent.id.clone(),
                    status: AgentActivityStatus::Unreachable,
                    http_status: None,
                    error: Some(format!("invalid agent URL: {e}")),
                });
                continue;
            }
        };
        let agent_id = agent.id.clone();
        let kind = agent.kind;
        let state_for_probe = state.clone();
        probes.spawn(async move {
            let (status, http_status, error) =
                probe_with(&base, &health_path, ACTIVITY_PROBE_TIMEOUT).await;
            let mut status = match status {
                AgentStatus::Ready => AgentActivityStatus::Ready,
                // 401/403: reachable but the cookie-less probe cannot tell
                // whether the webview session is signed in; the frontend shows
                // yellow only for an agent it has never loaded successfully.
                AgentStatus::NeedsSignIn => AgentActivityStatus::NeedsSignIn,
                AgentStatus::Unreachable => AgentActivityStatus::Unreachable,
            };
            // Kind-aware refinement: only a reachable agent can be working or
            // waiting, and a failed refinement read keeps `ready` (never the
            // reverse), so a status-endpoint hiccup cannot flip a healthy
            // agent red/yellow here — the webview session stays authoritative.
            if matches!(status, AgentActivityStatus::Ready) {
                status = refine_status(&state_for_probe, &agent_id, &base, kind, status).await;
            }
            (
                index,
                AgentActivityView {
                    agent_id,
                    status,
                    http_status,
                    error,
                },
            )
        });
    }

    while let Some(joined) = probes.join_next().await {
        if let Ok((index, view)) = joined {
            out[index] = Some(view);
        }
    }

    agents
        .iter()
        .enumerate()
        .map(|(index, agent)| {
            out[index].take().unwrap_or_else(|| AgentActivityView {
                agent_id: agent.id.clone(),
                status: AgentActivityStatus::Unreachable,
                http_status: None,
                error: Some("activity probe did not finish".into()),
            })
        })
        .collect()
}

/// Bring the agent's tunnel up (if it has one) and probe it. Never returns a
/// token or credential; the URL is the stored loopback base URL.
pub async fn prepare(state: &std::sync::Arc<AppState>, id: &str) -> Result<AgentLaunch, AppError> {
    let agent = state
        .get_agent(id)
        .ok_or_else(|| AppError::NotFound(format!("agent {id}")))?;
    // Re-validate the stored URL/health path: the config file is editable
    // outside the app, and a query/token in it must never reach the canvas.
    let normalized = normalize_url(&agent.url)?;
    let health_path = normalize_health_path(&agent.health_path)?;
    let base = Url::parse(&normalized)
        .map_err(|e| AppError::InvalidInput(format!("invalid agent URL: {e}")))?;

    let mut launch = AgentLaunch {
        agent_id: agent.id.clone(),
        url: normalized,
        tunnel_status: None,
        agent_status: AgentStatus::Unreachable,
        http_status: None,
        error: None,
    };

    if let Some(forward_id) = agent.forward_id.as_deref() {
        let Some(forward) = state.get_config(forward_id) else {
            launch.error = Some(format!(
                "forward '{forward_id}' used by agent '{}' no longer exists",
                agent.name
            ));
            return Ok(launch);
        };
        let tunnel = ensure_tunnel(state, &forward, TUNNEL_WAIT).await;
        launch.tunnel_status = Some(tunnel.status);
        if let Some(error) = tunnel.error {
            launch.error = Some(error);
            return Ok(launch);
        }
    }

    let (status, http_status, error) = probe(&base, &health_path).await;
    launch.agent_status = status;
    launch.http_status = http_status;
    launch.error = error;
    Ok(launch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_bare_host_port_and_localhost() {
        assert_eq!(
            normalize_url("127.0.0.1:43181").expect("bare host:port"),
            "http://127.0.0.1:43181/"
        );
        assert_eq!(
            normalize_url("http://localhost:43080/").expect("localhost"),
            "http://127.0.0.1:43080/"
        );
    }

    #[test]
    fn accepts_tailnet_base_urls_without_loopback() {
        assert_eq!(
            normalize_url("https://brian-desktop.mastodon-moth.ts.net/").expect("tailnet base"),
            "https://brian-desktop.mastodon-moth.ts.net/"
        );
        assert_eq!(
            normalize_url("https://brian-desktop.mastodon-moth.ts.net/admin")
                .expect("tailnet path"),
            "https://brian-desktop.mastodon-moth.ts.net/admin"
        );
        // Non-loopback http WITH an explicit port is the documented direct
        // tailnet form (port-less non-loopback http is rejected below).
        assert_eq!(
            normalize_url("http://tailnet-host:43080/").expect("tailnet http+port"),
            "http://tailnet-host:43080/"
        );
    }

    #[test]
    fn upgrades_http_tailnet_hosts_to_https() {
        // Tailscale Serve is TLS-only on named ports; a plaintext http base
        // earns "400 Client sent an HTTP request to an HTTPS server".
        assert_eq!(
            normalize_url("http://aspereo-gpu.mastodon-moth.ts.net:40576/")
                .expect("ts.net http+port"),
            "https://aspereo-gpu.mastodon-moth.ts.net:40576/"
        );
        assert_eq!(
            normalize_url("http://aspereo-gpu.mastodon-moth.ts.net/").expect("ts.net http bare"),
            "https://aspereo-gpu.mastodon-moth.ts.net/"
        );
        // Non-ts.net hosts keep their scheme.
        assert_eq!(
            normalize_url("http://192.168.1.50:40576/").expect("lan ip http+port"),
            "http://192.168.1.50:40576/"
        );
    }

    #[test]
    fn rejects_secrets_and_bad_urls() {
        for bad in [
            "http://127.0.0.1:43080/?token=secret",
            "https://brian-desktop.mastodon-moth.ts.net/app/pair#A73AlEJfFj_2ngG9FJVvwQ",
            "http://user:pw@127.0.0.1:43080/",
            "http://user:pw@brian-desktop.mastodon-moth.ts.net/",
            "http://127.0.0.1/",
            "http://tailnet-host/",
            "ftp://127.0.0.1:43080/",
        ] {
            assert!(normalize_url(bad).is_err(), "expected rejection: {bad}");
        }
    }

    #[test]
    fn health_path_defaults_and_validates() {
        assert_eq!(normalize_health_path("").expect("default"), "/");
        assert_eq!(normalize_health_path(" /health ").expect("trim"), "/health");
        assert!(normalize_health_path("health").is_err());
        assert!(normalize_health_path("/health?x=1").is_err());
    }

    #[test]
    fn opencode_status_counts_envelope_shapes() {
        let active: serde_json::Value = serde_json::json!({"data": {"ses_a": {}, "ses_b": {}}});
        assert_eq!(status_count(&active), Some(2));
        let empty_active: serde_json::Value = serde_json::json!({"data": {}});
        assert_eq!(status_count(&empty_active), Some(0));
        let pending: serde_json::Value = serde_json::json!({"data": [{}]});
        assert_eq!(status_count(&pending), Some(1));
        let no_envelope: serde_json::Value = serde_json::json!({"unrelated": true});
        assert_eq!(status_count(&no_envelope), None);
        let wrong_type: serde_json::Value = serde_json::json!({"data": 3});
        assert_eq!(status_count(&wrong_type), None);
        let bare_array: serde_json::Value = serde_json::json!([{}, {}]);
        assert_eq!(status_count(&bare_array), None);
    }

    fn agent(id: &str) -> AgentConfig {
        AgentConfig {
            id: id.into(),
            name: id.into(),
            kind: AgentKind::Web,
            group_id: None,
            forward_id: None,
            url: "http://127.0.0.1:43080/".into(),
            health_path: "/".into(),
        }
    }

    #[test]
    fn reorder_agents_moves_known_ids_and_preserves_omitted() {
        let current = vec![agent("a"), agent("b"), agent("c")];
        // Request reverses b,c and omits a + names an unknown id.
        let ordered = vec!["c".to_string(), "b".to_string(), "zzz".to_string()];
        let out = reorder_agents(current, &ordered);
        // Requested known ids first (c, b), then the omitted one (a); unknown dropped.
        assert_eq!(
            out.iter().map(|a| a.id.clone()).collect::<Vec<_>>(),
            ["c", "b", "a"]
        );
    }

    #[tokio::test]
    async fn assign_group_moves_agent_to_end_and_validates_target() {
        use crate::state::models::TunnelGroup;
        use crate::state::AppState;
        use std::sync::Arc;

        let state = Arc::new(AppState::new_headless());
        for id in ["a", "b", "c"] {
            state.upsert_agent(agent(id));
        }
        state.upsert_group(TunnelGroup {
            id: "g1".into(),
            name: "Group".into(),
            color: None,
            order: 0,
            collapsed: false,
        });

        // Moving an agent into a known group sets groupId and moves it last.
        assign_group(&state, "a".into(), Some("g1".into()))
            .await
            .expect("assign");
        let agents = state.agents_snapshot();
        assert_eq!(
            agents.iter().map(|a| a.id.clone()).collect::<Vec<_>>(),
            ["b", "c", "a"]
        );
        assert_eq!(agents[2].group_id.as_deref(), Some("g1"));

        // `Some("")` means ungrouped.
        assign_group(&state, "a".into(), Some(String::new()))
            .await
            .expect("ungroup");
        assert_eq!(state.get_agent("a").and_then(|a| a.group_id), None);

        // Unknown target group and missing agent are NotFound.
        assert!(matches!(
            assign_group(&state, "a".into(), Some("nope".into())).await,
            Err(AppError::NotFound(msg)) if msg == "group nope"
        ));
        assert!(matches!(
            assign_group(&state, "missing".into(), None).await,
            Err(AppError::NotFound(msg)) if msg == "agent missing"
        ));
    }
}
