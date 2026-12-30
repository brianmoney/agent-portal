/**
 * TypeScript types mirroring the Rust models 1:1 (spec 04-DATA-MODEL.md).
 *
 * All Rust structs use `#[serde(rename_all = "camelCase")]`, so the wire format
 * is camelCase and matches these types exactly. Keep Rust models and this file
 * in lockstep — changing one without the other breaks the IPC contract
 * (AGENTS.md §1).
 */

// --- Forwards (spec 04 §1) ---

/**
 * A pinned SSH server host key (spec 03 §23). Public, not a secret: the key's
 * algorithm and SHA-256 fingerprint as OpenSSH prints them.
 */
export interface HostKeyPin {
  algorithm: string; // e.g. "ssh-ed25519"
  fingerprint: string; // e.g. "SHA256:…"
  /** When it was pinned (RFC3339); null for a key only seen, not pinned. */
  pinnedAt: string | null;
}

/** What a refused key was checked against. */
export type HostKeySource = "pinned" | "knownHosts";

/**
 * The server presented a key that does not match the expected one. Lives on
 * the tunnel's runtime while it is parked in `error`; never auto-retried.
 */
export interface HostKeyMismatch {
  /** The pin; null when the conflict came from `~/.ssh/known_hosts`. */
  expected: HostKeyPin | null;
  presented: HostKeyPin;
  source: HostKeySource;
}

export interface ForwardConfig {
  id: string;
  name: string;
  sshHost: string;
  sshPort: number; // u16
  sshUsername: string;
  identityFilePath: string | null;
  hasStoredPassword: boolean;
  localBindAddress: string;
  localPort: number;
  remoteHost: string;
  remotePort: number;
  keepAliveIntervalSec: number;
  keepAliveMaxCount: number;
  groupId: string | null;
  tags: string[];
  /**
   * Pinned on the first successful connection (trust on first use); cleared
   * by the backend when the SSH host or port changes. Never sent by the UI.
   */
  hostKey: HostKeyPin | null;
  /**
   * Name of the secret variable this forward takes its password from (spec 03
   * §24) instead of a password of its own; null when it has none. A name,
   * never a value.
   */
  passwordVariable: string | null;
  /**
   * On tunnel start, make sure `tailscale serve` is running on the SSH host
   * (https://<host>.ts.net:<remotePort> → 127.0.0.1:<remotePort> — served on
   * the agent's own port so several agents can share one host), starting it
   * if needed. An already-running serve is left untouched, and disconnecting
   * does not stop it.
   */
  startTailscaleServe: boolean;
  /**
   * Serve authority (`<node>` or `<node>:<port>`) captured the last time the
   * backend ensured the serve on the host (display-only); null until the
   * first successful ensure. The serve URL is `https://<serveNodeName>`.
   */
  serveNodeName: string | null;
}

/** Create/update payload — no `id`, no live state, no secret, no pin. */
export type ForwardInput = Omit<
  ForwardConfig,
  "id" | "hasStoredPassword" | "hostKey" | "serveNodeName"
>;

// --- Variables (spec 03 §24, 04 §14) ---

/**
 * A named value forwards reference. Plain variables can appear in a forward's
 * SSH username as `{{NAME}}`; secret ones can be its password. A secret value
 * is NEVER sent to the frontend — only `hasStoredValue`.
 */
export interface Variable {
  name: string;
  secret: boolean;
  /** The plain value; always "" for a secret variable. */
  value: string;
  /** A secret variable has a value in the keychain / secrets file. */
  hasStoredValue: boolean;
  /**
   * SSH servers (`host:port`, see `endpointKey`) a secret variable may be sent
   * to. The web UI adds one by proving the value (`allowVariableEndpoint`);
   * the desktop app and the CLI add them implicitly.
   */
  allowedEndpoints: string[];
}

/** `allow_variable_endpoint` payload — carries the secret, inbound only. */
export interface VariableEndpointInput {
  name: string;
  sshHost: string;
  sshPort: number;
  value: string;
}

/**
 * `save_variable` payload. Plain: `value` is required. Secret: `value` is the
 * new secret, or null to keep the stored one. Inbound only — never echoed.
 */
export interface VariableInput {
  name: string;
  secret: boolean;
  value: string | null;
}

// --- Groups & tags (spec 04 §2) ---

export interface TunnelGroup {
  id: string;
  name: string;
  color: string | null;
  order: number;
  collapsed: boolean;
}

export interface GroupInput {
  name: string;
  color: string | null;
  collapsed: boolean;
}

// --- Agents (fork extension; PLAN.md §4) ---

export type AgentKind = "dsh" | "opencode" | "web";

/**
 * A saved launcher entry for an HTTP-reachable agent. `url` is always the
 * loopback base URL (`http://127.0.0.1:<port>/`), never a token or sign-in
 * link — those are pasted in the canvas at runtime and never persisted.
 */
export interface AgentConfig {
  id: string;
  name: string;
  kind: AgentKind;
  /** Shared group/folder id (same groups as connections/forwards); null = Ungrouped. */
  groupId: string | null;
  /** Forward id to connect first; null opens `url` directly. */
  forwardId: string | null;
  url: string;
  /** Absolute path probed on the agent's origin to decide readiness. */
  healthPath: string;
}

/**
 * Create/update payload for an agent — no `id`. `groupId` omitted (or null)
 * inherits the chosen forward's group; `""` explicitly moves it to Ungrouped.
 */
export type AgentInput = Omit<AgentConfig, "id" | "groupId"> & {
  groupId?: string | null;
};

export type AgentStatus = "ready" | "needsSignIn" | "unreachable";

/**
 * Persisted main-window geometry (mirrors Rust `WindowGeometry`): logical
 * pixels, restored before the first show. Null on first run.
 */
export interface WindowGeometry {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Result of `prepare_agent` (PLAN.md §4.2). */
export interface AgentLaunch {
  agentId: string;
  url: string;
  /** null for a direct-URL agent (no tunnel touched). */
  tunnelStatus: ForwardStatus | null;
  agentStatus: AgentStatus;
  httpStatus: number | null;
  error: string | null;
}

/**
 * Passive sidebar activity: no tunnel connect, just a short health probe.
 * `working` / `waiting` are kind-aware refinements (OpenCode session status)
 * that only refine a reachable agent.
 */
export type AgentActivityStatus =
  | "ready"
  | "needsSignIn"
  | "unreachable"
  | "tunnelDown"
  | "connecting"
  | "working"
  | "waiting";

export interface AgentActivityView {
  agentId: string;
  status: AgentActivityStatus;
  httpStatus: number | null;
  error: string | null;
}

/**
 * Canvas-reported activity (mirrors Rust `CanvasActivity`): the injected
 * DSH watcher in an agent's canvas reports what the signed-in agent DOM
 * is doing — `working` (a turn is streaming), `waiting` (an approval /
 * question / plan-review prompt is on screen), `idle` (neither). Carried
 * by the `agents://activity` event; folded into the rail dot alongside
 * the probed `AgentActivityView`s.
 */
export type CanvasActivity = "working" | "waiting" | "idle";

// --- Settings (spec 04 §3) ---

export type ThemeMode = "system" | "light" | "dark";

export interface AppSettings {
  launchAtLogin: boolean;
  showNotifications: boolean;
  themeMode: ThemeMode;
  /** Pure-black backgrounds in dark mode (OLED). Only affects dark surfaces. */
  oledMode: boolean;
  /** Auto-hide the left menu to icons after a period of inactivity (default true). */
  railAutoHide: boolean;
  /** Idle seconds before the left menu auto-hides, clamped 1..=3600 (default 30). */
  railAutoHideSec: number;
  autoReconnect: boolean;
  autoReconnectDelaySec: number;
  autoReconnectMaxRetries: number;
  showInDock: boolean;
  autoCheckUpdates: boolean;
  lastSkippedVersion: string | null;
  /** Install the `tunnel-pilot` CLI on PATH at startup when no admin prompt is needed. */
  autoInstallCli: boolean;
}

// --- Status & stats (spec 04 §§4,5) ---

export type ForwardStatus =
  "disconnected" | "connecting" | "connected" | "disconnecting" | "error";

export interface TunnelStats {
  activeConnections: number;
  totalBytesUp: number; // safe as JS number up to 2^53 bytes (~9 PB)
  totalBytesDown: number;
  lastPingLatencyMs: number | null;
  connectedSince: string | null; // RFC3339
}

export interface ForwardRuntime {
  status: ForwardStatus;
  stats: TunnelStats;
  lastError: string | null;
  /** Set while parked in `error` on a refused host key. */
  hostKeyMismatch: HostKeyMismatch | null;
  /** A variable this live tunnel uses changed; it applies on reconnect. */
  needsReconnect: boolean;
}

// --- Logs (spec 04 §6) ---

export type LogLevel = "info" | "warning" | "error";

export interface LogEntry {
  level: LogLevel;
  tunnelName: string | null;
  message: string;
  timestamp: string; // "HH:mm:ss"
}

// --- Updater (spec 04 §7) ---

export interface UpdateStatus {
  available: boolean;
  version: string | null;
  notes: string | null;
  skipped: boolean;
  // Human-readable failure from a user-initiated check (Rust
  // `UpdateStatus.error: Option<String>`). `check_update` and the tray "Check
  // for Updates" now RETURN Ok(status) with the failure here + emit it via
  // `update://status` instead of throwing. Null/absent for silent startup
  // checks and successful checks, so the banner stays idle for benign cases.
  error?: string | null;
}

// --- App snapshot (spec 04 §8) ---

export interface AppSnapshot {
  forwards: ForwardConfig[];
  groups: TunnelGroup[];
  variables: Variable[];
  agents: AgentConfig[];
  settings: AppSettings;
  /** Null on first run (window geometry persistence). */
  windowGeometry: WindowGeometry | null;
  logs: LogEntry[];
  runtimes: [string, ForwardRuntime][];
  update: UpdateStatus;
  keychainAvailable: boolean;
}

// --- Backup (spec 04 §11) ---

export interface BackupFile {
  version: number;
  exportedAt: string | null;
  forwards: ForwardConfig[]; // no passwords; hasStoredPassword = false
  groups: TunnelGroup[]; // [] when importing a v1 backup
  /** Plain values, and secret variables by name only. Absent in older backups. */
  variables?: Variable[];
  /** Agents (base URLs only, no tokens or sign-in links). Absent in older backups. */
  agents?: AgentConfig[];
}

export type ImportMode = "replace" | "merge";

export interface ImportResult {
  imported: number;
  skipped: number;
  replaced: boolean;
  /** Agents added by the import. */
  agentsImported: number;
  /** Agents skipped as duplicates (merge only). */
  agentsSkipped: number;
}

// --- CLI on PATH (spec 02 §6.8 / 03 §20) ---

/** Where the `tunnel-pilot` shim can live. Mirrors Rust `ShimTarget`. */
export type ShimTarget = "userLocal" | "usrLocal";

/** What occupies a candidate shim path. Mirrors Rust `ShimState`. */
export type ShimState =
  "absent" | "linkedToCurrent" | "linkedElsewhere" | "notASymlink";

/** One candidate directory's inspection result. */
export interface ShimEntry {
  target: ShimTarget;
  /** Absolute path of the shim (`<dir>/tunnel-pilot`). */
  path: string;
  state: ShimState;
  /** Where the symlink points; `null` unless `state` is a link. */
  linkedPath: string | null;
  /** The directory exists (or can be created) and is writable without elevation. */
  writable: boolean;
  dirExists: boolean;
}

/** Result of `cli_shim_status` / `install_cli_shim` / `uninstall_cli_shim`. */
export interface CliShimStatus {
  /** False on platforms without a symlink shim story (Windows). */
  supported: boolean;
  /** A shim exists at one of the candidate paths. */
  installed: boolean;
  /** Path of the reported shim (first non-absent candidate). */
  path: string | null;
  target: ShimTarget | null;
  /** The reported shim resolves to the running app binary. */
  linksToCurrent: boolean;
  linkedPath: string | null;
  /** The reported shim points somewhere else — stale. */
  linkedElsewhere: boolean;
  /** A real file occupies the reported path; install/uninstall refuse it. */
  conflict: boolean;
  /** Where `installCliShim(undefined)` would install. */
  installTarget: ShimTarget | null;
  installPath: string | null;
  /** Installing at `installTarget` needs an administrator prompt. */
  needsElevation: boolean;
  currentExe: string | null;
  /** The running binary is a dev build under `target/` — install is refused. */
  devBuild: boolean;
  /** Every candidate, in preference order. */
  entries: ShimEntry[];
}

// --- Errors (src-tauri/src/error.rs) ---

/** `AppError` variant tags (`#[serde(tag = "kind", rename_all = "camelCase")]`). */
export type AppErrorKind =
  | "ssh"
  | "connection"
  | "portInUse"
  | "notFound"
  | "invalidInput"
  | "config"
  | "storage"
  | "backup"
  | "credential"
  | "updater"
  | "serialization"
  | "io"
  | "internal"
  | "unauthorized"
  | "hostKeyMismatch";

/** Every command rejects with this shape, over Tauri IPC and over HTTP alike. */
export interface AppError {
  kind: AppErrorKind;
  message: string;
}

// --- Canvas host (desktop only; spike surface) ---

/** Logical-pixel rectangle relative to the main window's client area. */
export interface CanvasBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

// --- Web transport (spec 02 §10) ---

/** `GET /api/session` — the only endpoint answered without a session. */
export interface WebSession {
  authenticated: boolean;
  version: string;
  edition: string;
}
