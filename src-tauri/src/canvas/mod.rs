//! Desktop canvas host (PLAN.md §4): one native child webview per opened
//! agent, overlaid on the main window's Agents stage. Agent web UIs are separate
//! origins with their own cookie-bound auth, so they must never be iframed into
//! the portal page; each child webview loads the agent URL directly with the
//! app's persistent WebView profile.
//!
//! Switching agents shows the already-loaded webview for that agent instead of
//! replacing/reloading the page (one webview per agent, hidden while another
//! is shown). `canvas_open` only creates a webview the first time; an existing
//! one is shown and repositioned. Reload is an explicit `canvas_navigate`.
//! The frontend drives this through `src/lib/canvas.ts`.
//!
//! Links clicked inside an agent page that point outside the agent's own
//! origin (external http(s), `target="_blank"`/`window.open` popups,
//! `mailto:`) open in the OS default browser instead of navigating the
//! canvas away or being silently blocked — see [`nav_disposition`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Url, WebviewUrl};

use crate::state::models::{AgentKind, CanvasActivity};
use crate::state::AppState;

use crate::error::{AppError, Result};

/// Prefix of every agent canvas webview label (`agent-canvas-<safe id>`).
pub const CANVAS_LABEL_PREFIX: &str = "agent-canvas-";

/// How long `canvas_open` waits for a new agent's loopback port to accept a
/// TCP connection before telling the user nothing is listening.
const PROBE_TIMEOUT: Duration = Duration::from_millis(1200);

/// Name of the canvas-activity plugin (see [`activity_plugin`]). The
/// injected watcher invokes `plugin:agent-activity|report`; Tauri ACL-gates
/// plugin commands from remote origins unless a capability grants them, so
/// the grant is added per canvas webview at creation time
/// ([`grant_activity_capability`]) — the main window never holds it, and
/// agent page content can only ever say what it is doing (working /
/// waiting / idle for its own agent id), never reach app commands.
pub const ACTIVITY_REPORT_CMD: &str = "plugin:agent-activity|report";

/// Build the activity-watcher initialization script for one agent's canvas.
///
/// The agent server has no cookie-less status API (DSH binds every route to
/// its launch-token cookie; OpenCode 401s `/api/*` without its session
/// cookie), so the only honest signal is the signed-in agent DOM itself.
/// Injected before any page script runs (Tauri guarantees init scripts
/// execute before the page's own scripts, on every navigation), it polls
/// the DOM every 2s and reports state changes over IPC:
///
/// - `working`: a turn is streaming (checked first — progress beats a
///   pending prompt elsewhere, matching `ops::agents::refine_status`).
///   - DSH: the composer stop button (`aria-label` = `input.stop`,
///     "Stop generating", localized) enabled + visible. Verified in
///     `dsh-client-ui-conversation` (the button is
///     `disabled: stopAction === void 0`, so enabled ⇔ stoppable).
///   - OpenCode: a session tab with `data-status=busy` (a running session
///     or a loading tab), a *visible* `data-mark=busy` (the activity ring),
///     or a visible `aria-busy=true` control. NOTE: OpenCode renders both
///     the busy ring and the attention dot in every tab and hides them with
///     CSS unless the tab's `data-status` matches — querying `[data-mark]`
///     without a visibility check matched the hidden busy ring on every
///     page and pinned every OpenCode dot to "working".
/// - `waiting`: a prompt that needs the user is pending.
///   - DSH: `[data-approval-key]` / `[data-question-key]` /
///     `[data-plan-review-key]` (stable data attributes in DSH's client
///     bundles, dsh-client-ui-approval / -user-questions).
///   - OpenCode: a session tab with `data-status=attention` (or a visible
///     `data-mark=attention` dot) — permission/form pending on an inactive
///     session tab. `unread` (finished work) is not waiting. With one
///     session streaming and another pending permission, busy must win.
/// - `idle`: neither.
///
/// Only state *changes* are reported (plus the first observation), so the
/// channel stays quiet. A rejected invoke is retried on the next tick
/// (`LAST` is rolled back) instead of being swallowed forever — if the
/// watcher installs before Tauri's IPC bridge exists, the first report
/// would otherwise be lost permanently. Anything unexpected is swallowed:
/// a watcher hiccup must never break the agent page it lives in.
fn activity_watcher_script(agent_id: &str, kind: &AgentKind) -> String {
    // The id is a uuid we generated, but escape defensively anyway: this
    // string becomes JavaScript in an untrusted page.
    let escaped = agent_id.replace('\\', "\\\\").replace('\'', "\\'");
    let detect = match kind {
        AgentKind::Dsh => {
            r#"
  function probe() {
    try {
      if (document.querySelector('[data-approval-key],[data-question-key],[data-plan-review-key]')) return 'waiting';
      var btns = document.querySelectorAll('button');
      for (var i = 0; i < btns.length; i++) {
        var b = btns[i];
        var label = (b.getAttribute('aria-label') || '') + ' ' + (b.textContent || '');
        if (/stop generating|停止生成/i.test(label) && eff(b)) return 'working';
      }
      return 'idle';
    } catch (e) { return null; }
  }"#
        }
        AgentKind::Opencode => {
            // Working beats waiting (mirrors ops::agents::refine_status):
            // a busy tab/mark anywhere means some session is streaming, even
            // if another inactive session has a permission pending
            // (`attention`). Checking attention first made the dot sit
            // yellow while a session was thinking whenever any other
            // session had a pending prompt. (`unread` is finished-work,
            // not waiting.)
            //
            // CRITICAL: OpenCode's tab template always renders the busy
            // activity ring (`data-mark=busy`) and the attention dot
            // (`data-mark=attention`); CSS shows one only when the enclosing
            // `[data-titlebar-tab]` has the matching `data-status`. So marks
            // must be checked for actual visibility — a bare `[data-mark]`
            // query matches the hidden busy ring on every page and makes
            // every OpenCode agent look permanently "working".
            r#"
  function visible(el) {
    if (!el) return false;
    try {
      if (el.getClientRects && el.getClientRects().length === 0) return false;
      var s = window.getComputedStyle(el);
      return !(s.display === 'none' || s.visibility === 'hidden');
    } catch (e) { return true; }
  }
  function probe() {
    try {
      var waiting = false;
      var tabs = document.querySelectorAll('[data-titlebar-tab][data-status]');
      for (var i = 0; i < tabs.length; i++) {
        var status = tabs[i].getAttribute('data-status');
        if (status === 'busy') return 'working';
        if (status === 'attention') waiting = true;
      }
      var marks = document.querySelectorAll('[data-mark]');
      for (var j = 0; j < marks.length; j++) {
        var m = marks[j].getAttribute('data-mark') || '';
        if ((m === 'busy' || m === 'attention') && visible(marks[j])) {
          if (m === 'busy') return 'working';
          waiting = true;
        }
      }
      if (waiting) return 'waiting';
      var busy = document.querySelectorAll('[aria-busy="true"]');
      for (var k = 0; k < busy.length; k++) {
        if (visible(busy[k])) return 'working';
      }
      return 'idle';
    } catch (e) { return null; }
  }"#
        }
        AgentKind::Web => {
            r#"
  function probe() { return 'idle'; }"#
        }
    };
    format!(
        r#"(function () {{
  var AGENT_ID = '{escaped}';
  var LAST = null;
  function eff(el) {{
    if (!el) return false;
    if (el.disabled) return false;
    var s = null;
    try {{ s = window.getComputedStyle(el); }} catch (e) {{ return true; }}
    return !(s.display === 'none' || s.visibility === 'hidden');
  }}
{detect}
  function tick() {{
    var state = probe();
    if (state === null || state === LAST) return;
    LAST = state;
    try {{
      var invoke = window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke;
      if (!invoke) {{ LAST = null; return; }}
      invoke('{ACTIVITY_REPORT_CMD}', {{ agentId: AGENT_ID, state: state }}).catch(function () {{ LAST = null; }});
    }} catch (e) {{ LAST = null; }}
  }}
  tick();
  setInterval(tick, 2000);
}})()"#
    )
}

/// The `report` command of the activity plugin: the injected DSH watcher
/// reports working / waiting / idle for its agent. Accepted only in the
/// exact shape the watcher sends — an agent id that still exists, is a
/// DSH agent, and whose canvas label matches the calling webview
/// (`agent-canvas-<safe id>`, the same sanitization [`canvas_label`]
/// builds) — plus one of the three closed states. Anything else is
/// dropped with `Ok(())`: untrusted page content gets no error oracle
/// and no reach into app commands (see [`ACTIVITY_REPORT_CMD`]).
#[tauri::command]
fn report(
    webview: tauri::Webview,
    app_state: tauri::State<'_, Arc<AppState>>,
    agent_id: String,
    state: String,
) {
    let activity = match state.as_str() {
        "working" => CanvasActivity::Working,
        "waiting" => CanvasActivity::Waiting,
        "idle" => CanvasActivity::Idle,
        _ => return,
    };
    // The caller must be that agent's own canvas webview…
    if webview.label() != canvas_label(&agent_id) {
        tracing::warn!(
            label = webview.label(),
            claimed = %agent_id,
            "canvas: activity report from a webview that is not that agent's canvas; dropped"
        );
        return;
    }
    // …for an agent that still exists and is a DSH or OpenCode agent (the
    // kinds with a DOM watcher). A report for a deleted agent (its canvas
    // is being torn down) is dropped, never resurrected into the map.
    match app_state.get_agent(&agent_id) {
        Some(agent) if agent.kind == AgentKind::Dsh || agent.kind == AgentKind::Opencode => {}
        other => {
            tracing::warn!(
                agent_id = %agent_id,
                kind = ?other.map(|a| a.kind),
                "canvas: activity report dropped (agent missing or unsupported kind)"
            );
            return;
        }
    }
    // INFO (not DEBUG): the Activity log's default filter hides DEBUG, and
    // this line is the only proof the watcher channel works end to end.
    // The watcher only reports state *changes*, so volume stays tiny.
    tracing::info!(agent_id = %agent_id, state = ?activity, "canvas: activity report");
    app_state.report_canvas_activity(&agent_id, activity);
}

/// The canvas-activity plugin: exactly one command (`report`), reachable
/// from remote origins only where a runtime capability grants it (per
/// canvas webview, see [`grant_activity_capability`]). Registered in
/// `lib.rs` alongside the other plugins.
pub fn activity_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry, ()> {
    // The command MUST be named `report`: JS invokes
    // `plugin:agent-activity|report` and Tauri matches the part after `|`
    // against the registered fn name. (`report_activity` here rejected
    // every watcher invoke with "Command report not found" — the reason
    // no working/waiting dot ever appeared.)
    tauri::plugin::Builder::new("agent-activity")
        .invoke_handler(tauri::generate_handler![report])
        .build()
}

/// Grant one canvas webview the ability to invoke the activity plugin
/// from its remote origin. Tauri 2 ACL-gates plugin commands from
/// non-local origins (webview/mod.rs `on_message`): without this, the
/// watcher's invoke is rejected before it reaches Rust. Scoped to this
/// one webview label and this one permission (`agent-activity:allow-report`
/// names the plugin's single command) — the main window and every other
/// webview never hold it.
///
/// Labels are dynamic (`agent-canvas-<id>`), so the capability cannot be
/// a static file; it is registered at runtime when the DSH canvas is
/// created. Registration failures are logged, not fatal: worst case the
/// dot falls back to reachability-only, exactly as before this feature.
fn grant_activity_capability(app: &AppHandle, label: &str, agent_url: &Url) {
    use tauri::ipc::CapabilityBuilder;
    let origin = format!("{}://{}/*", agent_url.scheme(), agent_url.authority());
    let capability = CapabilityBuilder::new(format!("agent-activity-{label}"))
        .local(false)
        .remote(origin)
        .webview(label)
        .permission("agent-activity:allow-report");
    if let Err(e) = app.add_capability(capability) {
        tracing::warn!(label, error = %e, "canvas: could not grant activity-report capability");
    }
}

/// Hosts a canvas webview may navigate to in place, per webview label.
/// Populated from the URL a canvas is opened with and from each explicit
/// `canvas_navigate` URL (a pasted pairing link may live on the agent's
/// tailnet hostname, e.g. ohmydsh phone-pair `https://<host>/app/pair#<code>`).
/// Loopback hosts are always allowed in place; a user-clicked link to any
/// other http(s) host (or a `mailto:`) opens in the default browser instead
/// — see [`nav_disposition`].
static CANVAS_ALLOWED_HOSTS: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();

fn allowed_hosts() -> &'static Mutex<HashMap<String, Vec<String>>> {
    CANVAS_ALLOWED_HOSTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn remember_host(label: &str, parsed: &Url) {
    let Some(host) = parsed.host_str() else {
        return;
    };
    if is_loopback_host(host) {
        return;
    }
    let mut guard = allowed_hosts().lock().unwrap_or_else(|e| e.into_inner());
    let hosts = guard.entry(label.to_string()).or_default();
    if !hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
        hosts.push(host.to_string());
    }
}

fn forget_hosts(label: &str) {
    let mut guard = allowed_hosts().lock().unwrap_or_else(|e| e.into_inner());
    guard.remove(label);
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

/// Where a navigation leaving this canvas should go:
///
/// - `InCanvas`: the agent's own origin (loopback or a remembered agent
///   host) over http(s) — the page navigates in place, as before.
/// - `External`: a link to any other http(s) host, or a `mailto:` link —
///   open it in the OS default browser, never in the canvas. (The canvas
///   host allowlist exists so agent content cannot silently take the user
///   off-agent; a clicked link is the user's explicit instruction, so it
///   goes to the real browser instead of being swallowed.)
/// - `Blocked`: anything else (non-http(s) schemes, credential-bearing
///   URLs) — dropped, as before.
#[derive(Debug, PartialEq, Eq)]
enum NavDisposition {
    InCanvas,
    External,
    Blocked,
}

fn nav_disposition(target: &Url, label: &str) -> NavDisposition {
    let has_credentials = !target.username().is_empty() || target.password().is_some();
    match target.scheme() {
        "http" | "https" => {
            if has_credentials {
                return NavDisposition::Blocked;
            }
            let host_allowed = target.host_str().is_some_and(|h| {
                if is_loopback_host(h) {
                    return true;
                }
                allowed_hosts()
                    .lock()
                    .map(|map| {
                        map.get(label)
                            .is_some_and(|hosts| hosts.iter().any(|a| a.eq_ignore_ascii_case(h)))
                    })
                    .unwrap_or(false)
            });
            if host_allowed {
                NavDisposition::InCanvas
            } else {
                NavDisposition::External
            }
        }
        // mailto: has no host/credentials; the browser/OS handler opens the
        // user's mail app. A query carrying a literal (post-parse) newline
        // or carriage return — an attempted header smuggle — is blocked.
        // Every other scheme (tel:, file:, javascript:, custom app schemes,
        // data:, blob:) stays blocked here.
        "mailto" if target.query().is_none_or(|q| !q.contains(['\n', '\r'])) => {
            NavDisposition::External
        }
        _ => NavDisposition::Blocked,
    }
}

/// Redacted one-line description of an external URL for logs/reporting:
/// scheme+host only for http(s) (paths/queries can carry tokens — PLAN.md
/// §3.5: never log agent secrets); just the scheme otherwise.
fn external_url_summary(target: &Url) -> String {
    match target.scheme() {
        "http" | "https" => match target.host_str() {
            Some(host) => format!("{}://{host}", target.scheme()),
            None => target.scheme().to_string(),
        },
        scheme => scheme.to_string(),
    }
}

/// Open a link that leaves the canvas in the OS default browser.
///
/// The URL is logged only via [`external_url_summary`]'s redaction. Spawn
/// failures are logged the same way — the canvas page gets no feedback
/// either way.
fn open_external(label: &str, target: &Url) {
    let shown = external_url_summary(target);
    match crate::platform::browser::open_url(target.as_str()) {
        Ok(()) => tracing::info!(label, url = %shown, "canvas: link opened in default browser"),
        Err(e) => {
            tracing::warn!(label, url = %shown, error = %e, "canvas: could not open link in default browser")
        }
    }
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        // Skip "\x1b[…m" colour sequences.
        if chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c == 'm' {
                    break;
                }
            }
        }
    }
    out
}

fn extract_url_token(text: &str) -> &str {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    let start = lower
        .find("https://")
        .or_else(|| lower.find("http://"))
        .or_else(|| lower.find("ohmydsh://"));
    match start {
        Some(index) if index > 0 => trimmed[index..]
            .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')'))
            .next()
            .unwrap_or("")
            .trim_end_matches(|c| c == ',' || c == '.' || c == ';'),
        _ => trimmed.split_whitespace().next().unwrap_or(""),
    }
}

fn canvas_label(agent_id: &str) -> String {
    let safe: String = agent_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{CANVAS_LABEL_PREFIX}{safe}")
}

/// The agent id a canvas label was built from (inverse of [`canvas_label`]
/// for ids made of label-safe characters — every id we generate is a uuid).
fn canvas_agent_id(label: &str) -> String {
    label
        .strip_prefix(CANVAS_LABEL_PREFIX)
        .unwrap_or(label)
        .to_string()
}

/// Parse and normalise an agent canvas URL.
///
/// Plain HTTP(S) only, never with embedded credentials. Accepts:
/// - loopback base URLs (`http://127.0.0.1:<port>/`; `localhost` is rewritten
///   to `127.0.0.1` because agent sessions are origin-scoped, PLAN.md §3);
/// - tailnet-host URLs (base URLs exported by an agent, or one-time pairing
///   links like ohmydsh phone-pair `https://<tailnet-host>/app/pair#<code>`).
///
/// Accepts what a person types: a missing scheme defaults to `http://`.
pub(crate) fn parse_agent_url(raw: &str) -> Result<Url> {
    // Pull the URL out of pasted terminal text (e.g. a DSH "dsh web: http://…"
    // line) so a full output line can be pasted into the canvas bar.
    let stripped = strip_ansi(raw);
    let trimmed = extract_url_token(&stripped);
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "enter an agent URL, e.g. http://127.0.0.1:43181/".into(),
        ));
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
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::InvalidInput("agent URL has no host".into()))?
        .to_string();
    if host == "localhost" {
        parsed
            .set_host(Some("127.0.0.1"))
            .map_err(|_| AppError::InvalidInput("could not normalise localhost".into()))?;
    } else if is_loopback_host(&host) && parsed.port().is_none() {
        return Err(AppError::InvalidInput(
            "loopback agent URL must include its local port, e.g. http://127.0.0.1:43181/".into(),
        ));
    }
    Ok(parsed)
}

fn check_size(width: f64, height: f64) -> Result<()> {
    if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return Err(AppError::InvalidInput(
            "canvas bounds must be positive".into(),
        ));
    }
    Ok(())
}

fn check_position(x: f64, y: f64) -> Result<()> {
    if !x.is_finite() || !y.is_finite() {
        return Err(AppError::InvalidInput(
            "canvas position must be finite".into(),
        ));
    }
    Ok(())
}

/// Fail fast with a clear message when nothing listens on a new agent's port.
async fn ensure_listening(parsed: &Url) -> Result<()> {
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    let port = parsed.port_or_known_default().unwrap_or(80);
    let addrs = parsed
        .socket_addrs(|| None)
        .map_err(|e| AppError::Connection(format!("cannot resolve {host}:{port}: {e}")))?;
    if addrs.is_empty() {
        return Err(AppError::Connection(format!(
            "cannot resolve {host}:{port}"
        )));
    }
    let mut last_error = String::from("connection refused");
    for addr in addrs {
        match tokio::time::timeout(PROBE_TIMEOUT, tokio::net::TcpStream::connect(addr)).await {
            Ok(Ok(_stream)) => return Ok(()),
            Ok(Err(e)) => last_error = e.to_string(),
            Err(_) => last_error = String::from("timed out"),
        }
    }
    Err(AppError::Connection(format!(
        "nothing is listening on {host}:{port} ({last_error}) — start the agent or bring its tunnel up first"
    )))
}

/// Ask the user where a canvas download should go. Returns `None` when the
/// save dialog is cancelled (the download is then prevented, not silently
/// dropped into Downloads).
///
/// Called from WebView2's `DownloadStarting` handler on the main thread, so it
/// must not use `tauri-plugin-dialog`'s blocking API (that re-posts to the main
/// thread and waits, which would deadlock). rfd's synchronous dialog runs its
/// own modal loop directly; this is the same native dialog plugin uses.
fn choose_download_path(destination: &std::path::Path) -> Option<std::path::PathBuf> {
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("download");
    let mut dialog = rfd::FileDialog::new()
        .set_title("Save downloaded file")
        .set_file_name(file_name);
    if let Some(dir) = destination.parent() {
        if !dir.as_os_str().is_empty() {
            dialog = dialog.set_directory(dir);
        }
    }
    dialog.save_file()
}

/// Tiny-but-real bounds for a pre-warmed (hidden) canvas: large enough that
/// the agent page lays out at a desktop size, small enough to be unmistakable
/// in logs. The real pane bounds are applied on the next `canvas_open` show.
const PREWARM_WIDTH: f64 = 800.0;
const PREWARM_HEIGHT: f64 = 600.0;

/// Pre-create one agent's canvas webview and load its URL WITHOUT showing it,
/// so switching to that agent later is a show-only operation (no page load).
/// Used at boot for previously-ready agents. The webview is created hidden at
/// the prewarm size; the next `canvas_open` shows it at the real pane bounds
/// without reloading. Idempotent: an already-created webview is left alone.
/// A failed TCP pre-probe (agent/tunnel down) is NOT an error here — pre-warm
/// is best-effort and a down agent simply stays un-warmed; the webview is
/// still created so its page (and any re-sign-in prompt) loads in the
/// background and is hot once the agent comes up. The caller logs failures.
#[tauri::command]
pub async fn canvas_prewarm(
    app: AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    agent_id: String,
    url: String,
) -> Result<()> {
    let label = canvas_label(&agent_id);
    if app.get_webview(&label).is_some() {
        return Ok(());
    }
    let parsed = parse_agent_url(&url)?;
    // Best-effort probe: loopback agents get the same fail-fast message on a
    // real open; pre-warm just logs and proceeds so the page can still load
    // (and retry) in the background.
    if parsed.host_str().is_some_and(is_loopback_host) {
        if let Err(e) = ensure_listening(&parsed).await {
            tracing::info!(label = %label, error = %e, "canvas: pre-warm probe failed; loading anyway");
        }
    }
    remember_host(&label, &parsed);
    let window = app
        .get_window("main")
        .ok_or_else(|| AppError::NotFound("main window".into()))?;
    // NOTE: do NOT call `hide_other_canvases` here. Pre-warm runs in the
    // background (sequentially, over several seconds); hiding every other
    // canvas on each step would hide a canvas the user opened while the
    // pre-warm loop was still running. The new webview is hidden immediately
    // below and nothing else needs to change visibility.
    let nav_label = label.clone();
    let popup_label = label.clone();
    let popup_app = app.clone();
    let agent_kind = state.get_agent(&agent_id).map(|agent| agent.kind);
    let watcher = match agent_kind {
        Some(kind @ (AgentKind::Dsh | AgentKind::Opencode)) => {
            Some(activity_watcher_script(&agent_id, &kind))
        }
        _ => None,
    };
    if watcher.is_some() {
        grant_activity_capability(&app, &label, &parsed);
    }
    window
        .add_child(
            WebviewBuilder::new(label.clone(), WebviewUrl::External(parsed.clone()))
                .initialization_script(watcher.unwrap_or_default())
                .on_page_load(|webview, payload| {
                    let phase = match payload.event() {
                        PageLoadEvent::Started => "started",
                        PageLoadEvent::Finished => "finished",
                    };
                    tracing::info!(
                        label = webview.label(),
                        url = %payload.url(),
                        phase,
                        "canvas: page load"
                    );
                })
                .on_navigation(move |target| match nav_disposition(target, &nav_label) {
                    NavDisposition::InCanvas => true,
                    NavDisposition::External => {
                        open_external(&nav_label, target);
                        false
                    }
                    NavDisposition::Blocked => {
                        tracing::warn!(
                            label = %nav_label,
                            url = %target,
                            "canvas: blocked navigation"
                        );
                        false
                    }
                })
                .on_new_window(move |url, _features| {
                    match nav_disposition(&url, &popup_label) {
                        NavDisposition::InCanvas => {
                            if let Some(webview) = popup_app.get_webview(&popup_label) {
                                if let Err(e) = webview.navigate(url) {
                                    tracing::warn!(
                                        label = %popup_label,
                                        error = %e,
                                        "canvas: could not open new-window link in canvas"
                                    );
                                }
                            }
                        }
                        NavDisposition::External => open_external(&popup_label, &url),
                        NavDisposition::Blocked => {
                            tracing::warn!(
                                label = %popup_label,
                                url = %url,
                                "canvas: blocked new-window request"
                            );
                        }
                    }
                    NewWindowResponse::Deny
                })
                .on_download(|_webview, event| match event {
                    DownloadEvent::Requested { destination, .. } => {
                        let suggested = destination.clone();
                        match choose_download_path(&suggested) {
                            Some(path) => {
                                tracing::info!(file = %path.display(), "canvas: download destination chosen");
                                *destination = path;
                                true
                            }
                            None => {
                                tracing::info!("canvas: download cancelled");
                                false
                            }
                        }
                    }
                    DownloadEvent::Finished { path, success, .. } => {
                        tracing::info!(
                            path = ?path,
                            success,
                            "canvas: download finished"
                        );
                        true
                    }
                    _ => true,
                }),
            LogicalPosition::new(0.0, 0.0),
            LogicalSize::new(PREWARM_WIDTH, PREWARM_HEIGHT),
        )
        .map_err(|e| AppError::Internal(format!("create canvas webview: {e}")))?;
    // Hide immediately: the webview starts visible by default.
    if let Some(webview) = app.get_webview(&label) {
        if let Err(e) = webview.hide() {
            tracing::warn!(label = %label, error = %e, "canvas: pre-warm hide failed");
        }
    }
    tracing::info!(label = %label, url = %parsed, "canvas: pre-warmed (hidden)");
    Ok(())
}

/// Hide every other agent canvas webview while `keep` is the one shown. Kept
/// webviews stay loaded (no reload) so switching back is instant.
fn hide_other_canvases(app: &AppHandle, keep: &str) {
    for (label, webview) in app.webviews() {
        if label.starts_with(CANVAS_LABEL_PREFIX) && label != keep {
            if let Err(e) = webview.hide() {
                tracing::warn!(label = %label, error = %e, "canvas: hide failed");
            }
        }
    }
}

/// Open an agent's canvas.
///
/// - First time: validate the URL/port, create the child webview for this
///   agent, load `url` (base URL or a pairing link), show it and hide the
///   other agents' canvases.
/// - Existing tab: show it and update its bounds — **never navigate/reload**
///   on a switch, so the agent keeps its page state.
///
/// Async because `Window::add_child` and the TCP probe wait.
#[tauri::command]
pub async fn canvas_open(
    app: AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    agent_id: String,
    url: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<()> {
    check_size(width, height)?;
    check_position(x, y)?;
    let label = canvas_label(&agent_id);

    if let Some(existing) = app.get_webview(&label) {
        existing
            .show()
            .map_err(|e| AppError::Internal(format!("show canvas: {e}")))?;
        existing
            .set_position(LogicalPosition::new(x, y))
            .map_err(|e| AppError::Internal(format!("move canvas webview: {e}")))?;
        existing
            .set_size(LogicalSize::new(width, height))
            .map_err(|e| AppError::Internal(format!("resize canvas webview: {e}")))?;
        hide_other_canvases(&app, &label);
        tracing::info!(label = %label, "canvas: shown (kept loaded)");
        return Ok(());
    }

    // Only probe loopback agents from this machine; a tailnet host may be
    // routed/resolved by Tailscale and is left to WebView2.
    let parsed = parse_agent_url(&url)?;
    if parsed.host_str().is_some_and(is_loopback_host) {
        ensure_listening(&parsed).await?;
    }
    remember_host(&label, &parsed);

    let window = app
        .get_window("main")
        .ok_or_else(|| AppError::NotFound("main window".into()))?;

    hide_other_canvases(&app, &label);
    let nav_label = label.clone();
    // The popup handler needs its own captures: `nav_label` is moved into
    // the navigation closure below.
    let popup_label = label.clone();
    let popup_app = app.clone();
    // Activity watcher for the kinds with no cookie-less status API:
    // DSH (every route behind its launch-token cookie) and OpenCode
    // (`/api/*` 401s without a session cookie — verified live). Injected
    // before the page's own scripts on every load/navigation, including
    // pairing-link navigations (a navigated webview keeps its builder
    // init scripts), so the signed-in DOM is observed from the first paint.
    let agent_kind = state.get_agent(&agent_id).map(|agent| agent.kind);
    let watcher = match agent_kind {
        Some(kind @ (AgentKind::Dsh | AgentKind::Opencode)) => {
            Some(activity_watcher_script(&agent_id, &kind))
        }
        _ => None,
    };
    if watcher.is_some() {
        grant_activity_capability(&app, &label, &parsed);
        tracing::info!(label = %label, "canvas: activity watcher + capability granted");
    }
    window
        .add_child(
            WebviewBuilder::new(label.clone(), WebviewUrl::External(parsed.clone()))
                .initialization_script(watcher.unwrap_or_default())
                .on_page_load(|webview, payload| {
                    let phase = match payload.event() {
                        PageLoadEvent::Started => "started",
                        PageLoadEvent::Finished => "finished",
                    };
                    tracing::info!(
                        label = webview.label(),
                        url = %payload.url(),
                        phase,
                        "canvas: page load"
                    );
                })
                .on_navigation(move |target| {
                    // The agent's own origin (loopback or a remembered agent
                    // host — its saved base and any pairing-link host it was
                    // explicitly navigated to) navigates in place. A link to
                    // anywhere else (`target` includes plain `<a href>`
                    // clicks) opens in the OS default browser instead of
                    // being swallowed, and the canvas stays put. Anything
                    // else is blocked outright. See `nav_disposition`.
                    match nav_disposition(target, &nav_label) {
                        NavDisposition::InCanvas => true,
                        NavDisposition::External => {
                            open_external(&nav_label, target);
                            false
                        }
                        NavDisposition::Blocked => {
                            tracing::warn!(
                                label = %nav_label,
                                url = %target,
                                "canvas: blocked navigation"
                            );
                            false
                        }
                    }
                })
                .on_new_window(move |url, _features| {
                    // `target="_blank"` links and `window.open(...)`:
                    // same-agent URLs open in this canvas (returning Allow
                    // would spawn a stray native window — the child webview
                    // has no window of its own — so navigate in place);
                    // anything leaving the agent goes to the default
                    // browser. `Deny` stops WebView2 from opening a popup.
                    match nav_disposition(&url, &popup_label) {
                        NavDisposition::InCanvas => {
                            if let Some(webview) = popup_app.get_webview(&popup_label) {
                                // Note: `Webview::navigate` (not a chain
                                // navigate) — a same-agent URL that *redirects*
                                // off-agent will be blocked by `on_navigation`
                                // rather than reaching the browser. Acceptable:
                                // only the initial URL is user-clicked here.
                                if let Err(e) = webview.navigate(url) {
                                    tracing::warn!(
                                        label = %popup_label,
                                        error = %e,
                                        "canvas: could not open new-window link in canvas"
                                    );
                                }
                            }
                        }
                        NavDisposition::External => open_external(&popup_label, &url),
                        NavDisposition::Blocked => {
                            tracing::warn!(
                                label = %popup_label,
                                url = %url,
                                "canvas: blocked new-window request"
                            );
                        }
                    }
                    NewWindowResponse::Deny
                })
                .on_download(|_webview, event| match event {
                    DownloadEvent::Requested { destination, .. } => {
                        let suggested = destination.clone();
                        match choose_download_path(&suggested) {
                            Some(path) => {
                                tracing::info!(file = %path.display(), "canvas: download destination chosen");
                                *destination = path;
                                true
                            }
                            None => {
                                tracing::info!("canvas: download cancelled");
                                false
                            }
                        }
                    }
                    DownloadEvent::Finished { path, success, .. } => {
                        tracing::info!(
                            path = ?path,
                            success,
                            "canvas: download finished"
                        );
                        true
                    }
                    _ => true,
                }),
            LogicalPosition::new(x, y),
            LogicalSize::new(width, height),
        )
        .map_err(|e| AppError::Internal(format!("create canvas webview: {e}")))?;

    tracing::info!(
        label = %label,
        url = %parsed,
        x,
        y,
        width,
        height,
        "canvas: opened"
    );
    Ok(())
}

/// Move/resize an agent's canvas webview (called on layout changes; no reload).
#[tauri::command]
pub fn canvas_set_bounds(
    app: AppHandle,
    agent_id: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<()> {
    check_size(width, height)?;
    check_position(x, y)?;
    let Some(webview) = app.get_webview(&canvas_label(&agent_id)) else {
        return Ok(());
    };
    webview
        .set_position(LogicalPosition::new(x, y))
        .map_err(|e| AppError::Internal(format!("move canvas webview: {e}")))?;
    webview
        .set_size(LogicalSize::new(width, height))
        .map_err(|e| AppError::Internal(format!("resize canvas webview: {e}")))?;
    Ok(())
}

/// Explicitly load a URL in an agent's canvas (Reload / pasted pairing link).
#[tauri::command]
pub fn canvas_navigate(app: AppHandle, agent_id: String, url: String) -> Result<()> {
    let label = canvas_label(&agent_id);
    let parsed = parse_agent_url(&url)?;
    let webview = app
        .get_webview(&label)
        .ok_or_else(|| AppError::NotFound("canvas is not open".into()))?;
    // A pairing link may live on a tailnet host, not just loopback: allow this
    // webview to navigate to that host for this explicit load.
    remember_host(&label, &parsed);
    webview
        .navigate(parsed)
        .map_err(|e| AppError::Internal(format!("navigate canvas: {e}")))?;
    Ok(())
}

/// Destroy one agent's canvas webview (agent deleted / explicit close).
#[tauri::command]
pub fn canvas_close(
    app: AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    agent_id: String,
) -> Result<()> {
    let label = canvas_label(&agent_id);
    forget_hosts(&label);
    state.clear_canvas_activity(&agent_id);
    if let Some(webview) = app.get_webview(&label) {
        webview
            .close()
            .map_err(|e| AppError::Internal(format!("close canvas webview: {e}")))?;
    }
    Ok(())
}

/// Hide every agent canvas webview (back to the cards / portal pane). The
/// webviews stay loaded so switching back is instant; nothing is reloaded.
#[tauri::command]
pub fn canvas_hide_all(app: AppHandle) -> Result<()> {
    for (label, webview) in app.webviews() {
        if label.starts_with(CANVAS_LABEL_PREFIX) {
            if let Err(e) = webview.hide() {
                tracing::warn!(label = %label, error = %e, "canvas: hide failed");
            }
        }
    }
    Ok(())
}

/// Destroy every agent canvas webview (view teardown / app exit).
#[tauri::command]
pub fn canvas_close_all(app: AppHandle, state: tauri::State<'_, Arc<AppState>>) -> Result<()> {
    let labels: Vec<String> = app
        .webviews()
        .into_keys()
        .filter(|label| label.starts_with(CANVAS_LABEL_PREFIX))
        .collect();
    for label in labels {
        forget_hosts(&label);
        state.clear_canvas_activity(&canvas_agent_id(&label));
        if let Some(webview) = app.get_webview(&label) {
            if let Err(e) = webview.close() {
                tracing::warn!(label = %label, error = %e, "canvas: close failed");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> Url {
        Url::parse(raw).expect("test URL must parse")
    }

    #[test]
    fn loopback_stays_in_canvas() {
        assert_eq!(
            nav_disposition(
                &url("http://127.0.0.1:43080/session/abc"),
                "agent-canvas-test"
            ),
            NavDisposition::InCanvas
        );
        assert_eq!(
            nav_disposition(&url("http://localhost:40576/"), "agent-canvas-test"),
            NavDisposition::InCanvas
        );
    }

    #[test]
    fn remembered_tailnet_host_stays_in_canvas() {
        let label = "agent-canvas-test-remembered";
        let parsed = url("https://brian-desktop.mastodon-moth.ts.net/app/pair#code");
        remember_host(label, &parsed);
        assert_eq!(
            nav_disposition(
                &url("https://brian-desktop.mastodon-moth.ts.net/sessions"),
                label
            ),
            NavDisposition::InCanvas
        );
        // A *different* label (another agent's canvas) does not inherit it.
        assert_eq!(
            nav_disposition(
                &url("https://brian-desktop.mastodon-moth.ts.net/sessions"),
                "agent-canvas-other"
            ),
            NavDisposition::External
        );
        forget_hosts(label);
    }

    #[test]
    fn external_http_and_mailto_go_to_default_browser() {
        assert_eq!(
            nav_disposition(
                &url("https://github.com/kalfian/tunnel-pilot"),
                "agent-canvas-test"
            ),
            NavDisposition::External
        );
        assert_eq!(
            nav_disposition(&url("mailto:owner@example.com"), "agent-canvas-test"),
            NavDisposition::External
        );
        assert_eq!(
            nav_disposition(
                &url("mailto:owner@example.com?subject=help"),
                "agent-canvas-test"
            ),
            NavDisposition::External
        );
    }

    #[test]
    fn other_schemes_and_credentials_are_blocked() {
        for raw in [
            "tel:+15551234567",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<h1>x</h1>",
            "ftp://example.com/file",
            "https://user:pass@example.com/",
            "https://user@example.com/",
            // mailto with a literal newline in the query (header smuggle;
            // the url parser accepts it unescaped into the query slice).
            "mailto:owner@example.com?subject=a\nbcc:evil@example.com",
        ] {
            assert_eq!(
                nav_disposition(&url(raw), "agent-canvas-test"),
                NavDisposition::Blocked,
                "{raw} must be blocked"
            );
        }
    }

    #[test]
    fn external_summary_redacts_path_query_and_fragment() {
        assert_eq!(
            external_url_summary(&url("https://github.com/owner/repo?token=secret#frag")),
            "https://github.com"
        );
        assert_eq!(
            external_url_summary(&url("http://127.0.0.1:43080/connect?token=secret")),
            "http://127.0.0.1"
        );
        assert_eq!(
            external_url_summary(&url("mailto:owner@example.com?subject=x")),
            "mailto"
        );
    }
}
