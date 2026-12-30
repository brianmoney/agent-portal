//! Wire/domain models shared across IPC and the engine (spec 04).
//!
//! All serde structs use `#[serde(rename_all = "camelCase")]` so the JSON wire
//! format matches the TypeScript types 1:1 (AGENTS.md §1, spec 04 Conventions).
//! Only the models needed by the M1 SSH engine live here; the remaining models
//! (groups, logs, backup, update) are added with their subsystems (M2/M4/M6).

use serde::{Deserialize, Serialize};

/// A tunnel identifier (uuid v4) — spec 03 Conventions.
pub type TunnelId = String;

/// A pinned SSH server host key (spec 03 §23, 04 §1). Public information, not
/// a secret: the key's algorithm and its SHA-256 fingerprint, as OpenSSH prints
/// them (`ssh-ed25519`, `SHA256:…`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyPin {
    pub algorithm: String,
    pub fingerprint: String,
    /// When it was pinned (RFC 3339); `None` for a key only seen, not pinned.
    #[serde(default)]
    pub pinned_at: Option<String>,
}

/// What the presented key was checked against when it was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostKeySource {
    /// The key pinned on this forward.
    Pinned,
    /// An entry in the user's `~/.ssh/known_hosts` (read-only).
    KnownHosts,
}

/// The server presented a key that does not match the expected one — possible
/// interception, or a reinstalled server (spec 03 §23). Kept on the tunnel's
/// runtime until the user trusts the new key or the tunnel is torn down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyMismatch {
    /// The pinned key (`None` when the conflict came from `known_hosts`).
    pub expected: Option<HostKeyPin>,
    /// What the server offered this time.
    pub presented: HostKeyPin,
    pub source: HostKeySource,
}

/// SSH local-forward configuration (spec 04 §1).
///
/// The plaintext password is NOT part of this model — secrets live in the
/// keychain/fallback store (spec 03 §9). `#[serde(default)]` on the v2-only and
/// runtime-normalized fields lets a lenient v1 backup entry parse (F19, spec 04 §11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardConfig {
    pub id: String,
    pub name: String,
    pub ssh_host: String,
    #[serde(default = "default_ssh_port")]
    pub ssh_port: u16,
    pub ssh_username: String,
    #[serde(default)]
    pub identity_file_path: Option<String>,
    #[serde(default)]
    pub has_stored_password: bool,
    #[serde(default = "default_bind_address")]
    pub local_bind_address: String,
    pub local_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
    #[serde(default = "default_keepalive_interval")]
    pub keep_alive_interval_sec: u32,
    #[serde(default = "default_keepalive_max")]
    pub keep_alive_max_count: u32,
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// The server's host key, pinned on the first successful connection
    /// (trust-on-first-use) and verified on every later one (spec 03 §23).
    /// Cleared when the SSH host or port changes. Never set from user input.
    #[serde(default)]
    pub host_key: Option<HostKeyPin>,
    /// The secret variable this forward takes its password from (spec 03 §24),
    /// instead of a password of its own. A name, never a value.
    #[serde(default)]
    pub password_variable: Option<String>,
    /// When true, on tunnel (re)connect Agent Portal ensures `tailscale serve`
    /// forwards https://<node>.ts.net:<remote_port> →
    /// http://127.0.0.1:<remote_port> on the remote host (serving on the
    /// agent's own port so several agents can share one host); an already
    /// running serve for this port is adopted, never overwritten; disconnect
    /// does NOT stop it (deliberate phase-1 behaviour — phone access persists).
    #[serde(default)]
    pub start_tailscale_serve: bool,
    /// Serve authority (`<node>` or `<node>:<port>`) captured the last time
    /// Portal ensured the serve (from the host's own `serve status`/start
    /// output). Display-only: the serve URL is `https://<authority>`; the
    /// frontend falls back to deriving one from `ssh_host` + `remote_port`
    /// when this is unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serve_node_name: Option<String>,
}

fn default_ssh_port() -> u16 {
    22
}
fn default_bind_address() -> String {
    "127.0.0.1".to_string()
}
fn default_keepalive_interval() -> u32 {
    30
}
fn default_keepalive_max() -> u32 {
    5
}

impl ForwardConfig {
    /// Effective keepalive interval in seconds (spec 03 §2): `0 → 10` for faster
    /// VPN-death detection; otherwise the configured value.
    pub fn effective_keepalive_interval_sec(&self) -> u64 {
        if self.keep_alive_interval_sec == 0 {
            10
        } else {
            self.keep_alive_interval_sec as u64
        }
    }

    /// Effective keepalive max-count (spec 03 §2): `0 → 3`; otherwise the
    /// configured value. Maps directly to `russh` `client::Config.keepalive_max`.
    pub fn effective_keepalive_max(&self) -> usize {
        if self.keep_alive_max_count == 0 {
            3
        } else {
            self.keep_alive_max_count as usize
        }
    }

    /// Derived (not persisted): auth needs a password because there is no
    /// identity file, no stored secret and no password variable (spec 04 §1).
    pub fn needs_password(&self) -> bool {
        self.identity_file_path.is_none()
            && !self.has_stored_password
            && self.password_variable.is_none()
    }

    /// Whether this forward uses variable `name` — in its username template or
    /// as its password.
    pub fn uses_variable(&self, name: &str) -> bool {
        self.password_variable.as_deref() == Some(name)
            || crate::variables::references(&self.ssh_username, name)
    }
}

/// A folder that forwards can belong to (new in v2, spec 04 §2). A forward has
/// at most one exclusive `group_id`; ungrouped forwards render under a default
/// section. `collapsed` is persisted (F13) so folder state survives restarts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    pub order: u32,
    #[serde(default)]
    pub collapsed: bool,
}

/// Create/update payload for a group (spec 04 §2) — no `id`, no `order`
/// (assigned by the backend on create; preserved on update).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupInput {
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub collapsed: bool,
}

/// Create/update payload — no `id`, no live state, no secret (spec 04 §1).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardInput {
    pub name: String,
    pub ssh_host: String,
    pub ssh_port: u16,
    pub ssh_username: String,
    pub identity_file_path: Option<String>,
    pub local_bind_address: String,
    pub local_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
    pub keep_alive_interval_sec: u32,
    pub keep_alive_max_count: u32,
    pub group_id: Option<String>,
    pub tags: Vec<String>,
    /// Name of a secret variable to use as the password (spec 03 §24). Absent
    /// in older clients' payloads, hence the default.
    #[serde(default)]
    pub password_variable: Option<String>,
    /// When true, on tunnel (re)connect Agent Portal ensures `tailscale serve`
    /// forwards https://<node>.ts.net:<remote_port> →
    /// http://127.0.0.1:<remote_port> on the remote host (serving on the
    /// agent's own port so several agents can share one host); an already
    /// running serve for this port is adopted, never overwritten; disconnect
    /// does NOT stop it (deliberate phase-1 behaviour — phone access persists).
    #[serde(default)]
    pub start_tailscale_serve: bool,
}

/// A named value forwards can reference (spec 03 §24, 04 §14). A secret
/// variable's value lives only in the credential store: this struct — the one
/// that is persisted, emitted and returned — never carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variable {
    pub name: String,
    #[serde(default)]
    pub secret: bool,
    /// The value of a plain variable; always empty for a secret one.
    #[serde(default)]
    pub value: String,
    /// A secret variable has a value in the credential store.
    #[serde(default)]
    pub has_stored_value: bool,
    /// SSH servers (`host:port`, see `ops::variables::endpoint_key`) a secret
    /// variable may be sent to (spec 03 §24). A server joins the list when a
    /// local driver (desktop / CLI) binds it, or when the web UI proves it
    /// knows the value. Public information; never imported from a backup.
    #[serde(default)]
    pub allowed_endpoints: Vec<String>,
}

/// `allow_variable_endpoint` payload (web UI): allow secret variable `name`
/// to be sent to `ssh_host:ssh_port` by proving the value. Carries a secret,
/// so no `Debug` and never logged.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VariableEndpointInput {
    pub name: String,
    pub ssh_host: String,
    pub ssh_port: u16,
    pub value: String,
}

/// Create/update payload for a variable. Carries a secret for a secret
/// variable, so it has no `Debug` and is never logged (AGENTS §8).
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VariableInput {
    pub name: String,
    #[serde(default)]
    pub secret: bool,
    /// Plain: the value (required). Secret: the new secret, or `None` to keep
    /// the stored one.
    #[serde(default)]
    pub value: Option<String>,
}

// --- Agents (fork extension; PLAN.md §4) ---

/// An agent identifier (uuid v4).
pub type AgentId = String;

/// The closed set of supported agent UIs (PLAN.md §4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Dsh,
    Opencode,
    Web,
}

fn default_agent_kind() -> AgentKind {
    AgentKind::Web
}

fn default_health_path() -> String {
    "/".to_string()
}

/// A saved launcher entry for an HTTP-reachable AI agent (PLAN.md §4.1).
///
/// `url` is always the base `http://127.0.0.1:<port>/` address: never a token
/// or sign-in link (those are pasted in the canvas at runtime). With
/// `forward_id` set, the portal connects that forward and waits for it before
/// probing `url`; `None` opens the URL directly without touching a tunnel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentConfig {
    pub id: AgentId,
    pub name: String,
    #[serde(default = "default_agent_kind")]
    pub kind: AgentKind,
    /// Shared tunnel group/folder (PLAN.md §4.1), same groups as forwards.
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub forward_id: Option<String>,
    pub url: String,
    #[serde(default = "default_health_path")]
    pub health_path: String,
}

/// Create/update payload for an agent (PLAN.md §4.1) — no `id`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInput {
    pub name: String,
    pub kind: AgentKind,
    /// Group id; `Some("")` explicitly ungroups a forward-backed agent when
    /// the forward has a group, `None` inherits a chosen forward's group.
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub forward_id: Option<String>,
    pub url: String,
    #[serde(default = "default_health_path")]
    pub health_path: String,
}

/// Outcome of the agent's HTTP health probe (PLAN.md §4.2):
/// 2xx/3xx → `ready`; 401/403 → `needsSignIn`; anything else → `unreachable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentStatus {
    Ready,
    NeedsSignIn,
    Unreachable,
}

/// Result of `prepare_agent` (PLAN.md §4.2). `tunnelStatus` is `None` for a
/// direct-URL agent; `error` carries the stage-specific failure while
/// `agentStatus` stays `unreachable`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentLaunch {
    pub agent_id: AgentId,
    pub url: String,
    pub tunnel_status: Option<ForwardStatus>,
    pub agent_status: AgentStatus,
    pub http_status: Option<u16>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Coarse per-agent activity reported without a tunnel connect (sidebar dot):
/// any HTTP answer (including 401/403, which means "reachable, may need
/// sign-in") is `ready`; a network failure/5xx is `unreachable`; an
/// unconnected forward is `tunnelDown`; `connecting` while it dials.
///
/// `working` / `waiting` are kind-aware refinements for agents whose server
/// exposes a passive status surface (today: OpenCode's `GET /api/session/active`
/// + permission/form lists). They only ever *refine* a reachable agent — a
///   failed status read falls back to `ready`, never the other way round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentActivityStatus {
    Ready,
    NeedsSignIn,
    Unreachable,
    TunnelDown,
    Connecting,
    /// At least one session is actively running (kind-aware probe).
    Working,
    /// Idle, but a permission/form/question is waiting for the user.
    Waiting,
}

/// One agent's passive activity sample (`get_agent_activity`). `error` is set
/// for `unreachable` / `tunnelDown` / `connecting` tooltips; no URL query or
/// token ever reaches it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentActivityView {
    pub agent_id: AgentId,
    pub status: AgentActivityStatus,
    pub http_status: Option<u16>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Canvas-reported activity for engines with no cookie-less status API
/// (today: DSH). The injected watcher (`canvas::activity_watcher_script`)
/// observes the signed-in agent DOM and reports `working` (a turn is
/// streaming) / `waiting` (an approval/question/plan-review prompt is on
/// screen) / `idle` (neither). Carried by `agents://activity`; the frontend
/// folds it into the same dot as the probed `AgentActivityView`s. Deliberately
/// a closed set of three states — agent page content can never inject
/// reachability/tunnel states, only say what it is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CanvasActivity {
    Working,
    Waiting,
    Idle,
}

/// Payload for `agents://activity`: one agent's canvas-reported state.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentActivityEvent {
    pub agent_id: AgentId,
    pub activity: CanvasActivity,
}

/// The 5-state tunnel status (spec 04 §4). `disconnecting` is a real transient
/// (clicks ignored while in it); `error` allows retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ForwardStatus {
    Disconnected,
    Connecting,
    Connected,
    Disconnecting,
    Error,
}

/// Per-tunnel stats snapshot emitted on `tunnel://stats` (spec 04 §5).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelStats {
    pub active_connections: usize,
    pub total_bytes_up: u64,
    pub total_bytes_down: u64,
    pub last_ping_latency_ms: Option<u64>,
    pub connected_since: Option<String>,
}

/// Combined runtime view returned by `get_forward_runtime` / in `AppSnapshot`
/// (spec 04 §5).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardRuntime {
    pub status: ForwardStatus,
    pub stats: TunnelStats,
    pub last_error: Option<String>,
    /// Set while the tunnel is parked because the server's host key changed.
    #[serde(default)]
    pub host_key_mismatch: Option<HostKeyMismatch>,
    /// A variable this live tunnel uses changed after it dialled: the new value
    /// applies on the next connection (spec 03 §24).
    #[serde(default)]
    pub needs_reconnect: bool,
}

/// Application settings (spec 04 §3). Only the fields the M1 engine reads
/// (`auto_reconnect`, delay, max-retries) are load-bearing here; the rest are
/// carried for the persisted mirror (M2).
///
/// Every field carries `#[serde(default)]` (with the correct v1 default) so a
/// partial or legacy settings block MERGES with defaults field-by-field: a file
/// missing one key keeps every other configured value instead of resetting the
/// whole struct to `Default`. The defaults below MUST stay in lockstep with the
/// [`Default`] impl (both delegate to the same free functions).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default = "default_true")]
    pub launch_at_login: bool,
    #[serde(default = "default_true")]
    pub show_notifications: bool,
    #[serde(default = "default_theme_mode")]
    pub theme_mode: ThemeMode,
    /// Pure-black (`#000000`) backgrounds in dark mode for OLED displays. Off by
    /// default; only affects dark-mode surfaces (spec 05, Appearance).
    #[serde(default)]
    pub oled_mode: bool,
    /// Auto-hide the left menu to icons after a period of inactivity. On by
    /// default (matches the original 30s behaviour). Off means the rail never
    /// auto-collapses; the manual chevron toggle still works.
    #[serde(default = "default_true")]
    pub rail_auto_hide: bool,
    /// Idle seconds before the left menu auto-hides (clamped 1..=3600 by the
    /// frontend). Default 30.
    #[serde(default = "default_rail_auto_hide_sec")]
    pub rail_auto_hide_sec: u32,
    #[serde(default = "default_true")]
    pub auto_reconnect: bool,
    #[serde(default = "default_reconnect_delay_sec")]
    pub auto_reconnect_delay_sec: u32,
    #[serde(default = "default_reconnect_max_retries")]
    pub auto_reconnect_max_retries: u32,
    #[serde(default)]
    pub show_in_dock: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub last_skipped_version: Option<String>,
    /// Put the `tunnel-pilot` CLI on `$PATH` automatically at startup when a
    /// candidate directory is writable without elevation (spec 03 §20). On by
    /// default; an install that would need an admin prompt is never done
    /// silently — that stays a Settings button.
    #[serde(default = "default_true")]
    pub auto_install_cli: bool,
}

fn default_true() -> bool {
    true
}
fn default_theme_mode() -> ThemeMode {
    ThemeMode::System
}
fn default_reconnect_delay_sec() -> u32 {
    5
}
fn default_reconnect_max_retries() -> u32 {
    3
}
fn default_rail_auto_hide_sec() -> u32 {
    30
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            launch_at_login: default_true(),
            show_notifications: default_true(),
            theme_mode: default_theme_mode(),
            oled_mode: false,
            rail_auto_hide: default_true(),
            rail_auto_hide_sec: default_rail_auto_hide_sec(),
            auto_reconnect: default_true(),
            auto_reconnect_delay_sec: default_reconnect_delay_sec(),
            auto_reconnect_max_retries: default_reconnect_max_retries(),
            show_in_dock: false,
            auto_check_updates: default_true(),
            last_skipped_version: None,
            auto_install_cli: default_true(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

/// A single in-memory log line (spec 04 §6). Not persisted; the ring buffer is
/// capped at 500 newest-first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub level: LogLevel,
    /// `None` for app-level (non-tunnel) logs.
    pub tunnel_name: Option<String>,
    pub message: String,
    /// Formatted local time `HH:mm:ss`.
    pub timestamp: String,
}

impl LogEntry {
    /// The Copy-All line format (spec 04 §6): `[HH:mm:ss] [LEVEL] [tunnel] message`
    /// — the `[tunnel]` segment is omitted when there is no tunnel name.
    pub fn formatted(&self) -> String {
        let level = match self.level {
            LogLevel::Info => "INFO",
            LogLevel::Warning => "WARNING",
            LogLevel::Error => "ERROR",
        };
        match &self.tunnel_name {
            Some(t) => format!("[{}] [{}] [{}] {}", self.timestamp, level, t, self.message),
            None => format!("[{}] [{}] {}", self.timestamp, level, self.message),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

/// Self-update availability snapshot (spec 04 §7). Returned by `check_update`
/// and carried in [`AppSnapshot`]; the real check is wired in M6.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub available: bool,
    pub version: Option<String>,
    pub notes: Option<String>,
    /// `version == settings.last_skipped_version`.
    pub skipped: bool,
    /// Human-readable error from a **user-initiated** `check_update` that failed
    /// (BUG 3). Always a plain STRING — never a serialized error object — so the
    /// FE renders it directly instead of `[object Object]`. `None` on success
    /// and on the startup/auto path (which logs-and-ignores failures and never
    /// sets this).
    pub error: Option<String>,
}

/// Persisted main-window geometry (logical pixels, monitor-clamped on
/// restore): the last position/size the window had, restored before the first
/// show of the next boot. Public UI state, never a secret. Carried in the
/// config document (`windowGeometry`) — NOT in backups, which only cover
/// forwards/groups/variables.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowGeometry {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl WindowGeometry {
    /// Sanity bounds for a persisted geometry: finite numbers, a sane window
    /// size (the frontend minimum is 560×480 per `tauri.conf.json`), and
    /// coordinates within a generous desktop-probing band. Anything else is
    /// discarded on restore rather than trusted blindly.
    pub fn is_sane(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width >= 560.0
            && self.height >= 480.0
            && self.width <= 16384.0
            && self.height <= 16384.0
            && self.x.abs() <= 65536.0
            && self.y.abs() <= 65536.0
    }
}

/// One-shot boot/rehydrate snapshot returned by `app_hydrate` (spec 04 §8). The
/// frontend fully rehydrates from this on window show — it holds no
/// authoritative state of its own (spec 02 §5).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    pub forwards: Vec<ForwardConfig>,
    pub groups: Vec<TunnelGroup>,
    pub variables: Vec<Variable>,
    pub agents: Vec<AgentConfig>,
    pub settings: AppSettings,
    pub logs: Vec<LogEntry>,
    /// Persisted main-window geometry (`None` on first run). The frontend
    /// restores a pre-warmed canvas's bounds preference from this too.
    #[serde(default)]
    pub window_geometry: Option<WindowGeometry>,
    /// `(forwardId, runtime)` pairs for every currently-live tunnel.
    pub runtimes: Vec<(String, ForwardRuntime)>,
    pub update: UpdateStatus,
    pub keychain_available: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_settings_partial_block_merges_with_defaults() {
        // A legacy/partial settings block sets ONE field; every other field must
        // fall back to its v1 default rather than the whole struct resetting.
        let json = r#"{ "showInDock": true }"#;
        let parsed: AppSettings = serde_json::from_str(json).expect("parse partial settings");

        // The one present field is honored...
        assert!(parsed.show_in_dock);
        // ...and the rest match the documented v1 defaults (NOT bool/int zero).
        let defaults = AppSettings::default();
        assert_eq!(parsed.launch_at_login, defaults.launch_at_login);
        assert_eq!(parsed.show_notifications, defaults.show_notifications);
        assert_eq!(parsed.theme_mode, defaults.theme_mode);
        assert_eq!(parsed.auto_reconnect, defaults.auto_reconnect);
        assert_eq!(
            parsed.auto_reconnect_delay_sec,
            defaults.auto_reconnect_delay_sec
        );
        assert_eq!(
            parsed.auto_reconnect_max_retries,
            defaults.auto_reconnect_max_retries
        );
        assert_eq!(parsed.auto_check_updates, defaults.auto_check_updates);
        assert_eq!(parsed.last_skipped_version, defaults.last_skipped_version);
        // A missing `oledMode` (older config) must default to false, not reset
        // its siblings above.
        assert!(!parsed.oled_mode);
        assert_eq!(parsed.oled_mode, defaults.oled_mode);
        // Auto-hide left menu defaults to on with a 30s wait.
        assert!(parsed.rail_auto_hide);
        assert_eq!(parsed.rail_auto_hide, defaults.rail_auto_hide);
        assert_eq!(parsed.rail_auto_hide_sec, 30);
        assert_eq!(parsed.rail_auto_hide_sec, defaults.rail_auto_hide_sec);
    }

    #[test]
    fn app_settings_oled_mode_roundtrips_and_preserves_siblings() {
        // A config that only flips `oledMode` on keeps every other field at its
        // documented default (per-field `#[serde(default)]` merge).
        let json = r#"{ "oledMode": true }"#;
        let parsed: AppSettings = serde_json::from_str(json).expect("parse oled-only settings");
        let defaults = AppSettings::default();
        assert!(parsed.oled_mode);
        assert_eq!(parsed.theme_mode, defaults.theme_mode);
        assert_eq!(parsed.launch_at_login, defaults.launch_at_login);
        assert_eq!(parsed.auto_reconnect, defaults.auto_reconnect);
    }

    #[test]
    fn window_geometry_sanity_bounds() {
        let ok = WindowGeometry {
            x: 100.0,
            y: -50.0,
            width: 860.0,
            height: 640.0,
        };
        assert!(ok.is_sane());
        // Below the window minimum, non-finite, or absurd coordinates: rejected.
        assert!(!WindowGeometry { width: 100.0, ..ok }.is_sane());
        assert!(!WindowGeometry { x: f64::NAN, ..ok }.is_sane());
        assert!(!WindowGeometry {
            x: 1_000_000.0,
            ..ok
        }
        .is_sane());
    }

    #[test]
    fn app_settings_empty_block_equals_default() {
        let parsed: AppSettings = serde_json::from_str("{}").expect("parse empty settings");
        assert_eq!(parsed, AppSettings::default());
    }
}
