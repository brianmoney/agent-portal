/**
 * Typed IPC wrappers — the contract source of truth (AGENTS.md §1).
 *
 * ONE function per `#[tauri::command]` in spec 02 §6. Components MUST call these
 * wrappers, never `invoke()` with raw command strings. Argument keys are
 * camelCase (Tauri v2 maps them to the snake_case Rust parameters; the web
 * server takes the same objects, spec 02 §10). `invoke` comes from
 * `transport.ts`, which picks Tauri IPC or HTTP at runtime.
 *
 * NOTE (M0): the backend command handlers are still stubs (implemented M3/M4+),
 * so these are not yet called at runtime — they establish the typed surface.
 */

import { invoke } from "./transport";
import type {
  AgentActivityView,
  AgentConfig,
  AgentInput,
  AgentLaunch,
  AppSettings,
  AppSnapshot,
  CanvasBounds,
  CliShimStatus,
  ForwardConfig,
  ForwardInput,
  ForwardRuntime,
  GroupInput,
  ImportMode,
  ImportResult,
  LogEntry,
  ShimTarget,
  TunnelGroup,
  UpdateStatus,
  Variable,
  VariableEndpointInput,
  VariableInput,
} from "./types";

// --- Forwards (spec 02 §6.1) ---

export const listForwards = (): Promise<ForwardConfig[]> =>
  invoke("list_forwards");

export const createForward = (input: ForwardInput): Promise<ForwardConfig> =>
  invoke("create_forward", { input });

export const updateForward = (
  id: string,
  input: ForwardInput,
): Promise<ForwardConfig> => invoke("update_forward", { id, input });

export const deleteForward = (id: string): Promise<void> =>
  invoke("delete_forward", { id });

export const duplicateForward = (id: string): Promise<ForwardConfig> =>
  invoke("duplicate_forward", { id });

export const reorderForwards = (orderedIds: string[]): Promise<void> =>
  invoke("reorder_forwards", { orderedIds });

export const reorderAgents = (orderedIds: string[]): Promise<void> =>
  invoke("reorder_agents", { orderedIds });

export const connectForward = (id: string): Promise<void> =>
  invoke("connect_forward", { id });

export const disconnectForward = (id: string): Promise<void> =>
  invoke("disconnect_forward", { id });

export const retryForward = (id: string): Promise<void> =>
  invoke("retry_forward", { id });

export const startAll = (): Promise<void> => invoke("start_all");

export const stopAll = (): Promise<void> => invoke("stop_all");

export const getForwardRuntime = (id: string): Promise<ForwardRuntime> =>
  invoke("get_forward_runtime", { id });

export const copySshCommand = (id: string): Promise<string> =>
  invoke("copy_ssh_command", { id });

export const setForwardPassword = (
  id: string,
  password: string,
): Promise<void> => invoke("set_forward_password", { id, password });

export const clearForwardPassword = (id: string): Promise<void> =>
  invoke("clear_forward_password", { id });

/**
 * Pin exactly the key the server presented on its last refusal (spec 03 §23).
 * Rejects with `notFound` when nothing is pending. Does not reconnect — call
 * {@link retryForward} afterwards.
 */
export const trustHostKey = (id: string): Promise<ForwardConfig> =>
  invoke("trust_host_key", { id });

/** Drop the pinned host key; the next connection pins afresh. */
export const forgetHostKey = (id: string): Promise<ForwardConfig> =>
  invoke("forget_host_key", { id });

// --- Groups & tags (spec 02 §6.2) ---

// --- Variables (spec 02 §6.9) ---

export const listVariables = (): Promise<Variable[]> =>
  invoke("list_variables");

/** Create or change a variable. A secret value travels inbound only. */
export const saveVariable = (input: VariableInput): Promise<Variable> =>
  invoke("save_variable", { input });

/** Refused while any forward uses the variable. */
export const deleteVariable = (name: string): Promise<void> =>
  invoke("delete_variable", { name });

/**
 * Allow a secret variable to be sent to a server by proving its value (the
 * web UI's path before saving a tunnel on a new server). Inbound only.
 */
export const allowVariableEndpoint = (
  input: VariableEndpointInput,
): Promise<Variable> => invoke("allow_variable_endpoint", { input });

/** Stop sending a secret variable to a server (`host:port`). */
export const revokeVariableEndpoint = (
  name: string,
  endpoint: string,
): Promise<Variable> => invoke("revoke_variable_endpoint", { name, endpoint });

export const listGroups = (): Promise<TunnelGroup[]> => invoke("list_groups");

export const createGroup = (input: GroupInput): Promise<TunnelGroup> =>
  invoke("create_group", { input });

export const updateGroup = (
  id: string,
  input: GroupInput,
): Promise<TunnelGroup> => invoke("update_group", { id, input });

export const deleteGroup = (id: string): Promise<void> =>
  invoke("delete_group", { id });

export const reorderGroups = (orderedIds: string[]): Promise<void> =>
  invoke("reorder_groups", { orderedIds });

export const assignForwardGroup = (
  forwardId: string,
  groupId: string | null,
): Promise<void> => invoke("assign_forward_group", { forwardId, groupId });

export const startGroup = (groupId: string): Promise<void> =>
  invoke("start_group", { groupId });

export const stopGroup = (groupId: string): Promise<void> =>
  invoke("stop_group", { groupId });

export const listTags = (): Promise<string[]> => invoke("list_tags");

// --- Settings (spec 02 §6.3) ---

export const getSettings = (): Promise<AppSettings> => invoke("get_settings");

export const updateSettings = (input: AppSettings): Promise<AppSettings> =>
  invoke("update_settings", { input });

// --- Logs (spec 02 §6.4) ---

export const getLogs = (): Promise<LogEntry[]> => invoke("get_logs");

export const clearLogs = (): Promise<void> => invoke("clear_logs");

export const getLogsText = (): Promise<string> => invoke("get_logs_text");

// --- Backup (spec 02 §6.5) ---

export const exportBackup = (path: string): Promise<void> =>
  invoke("export_backup", { path });

export const importBackup = (
  path: string,
  mode: ImportMode,
): Promise<ImportResult> => invoke("import_backup", { path, mode });

/** Backup as JSON text (passwords stripped). Web mode downloads it as a file. */
export const exportBackupText = (): Promise<string> =>
  invoke("export_backup_text");

/** Import a backup from its JSON text. Web mode reads it from an upload. */
export const importBackupText = (
  content: string,
  mode: ImportMode,
): Promise<ImportResult> => invoke("import_backup_text", { content, mode });

// --- Updater (spec 02 §6.6) ---

export const checkUpdate = (): Promise<UpdateStatus> => invoke("check_update");

export const installUpdate = (): Promise<void> => invoke("install_update");

export const skipUpdate = (version: string): Promise<void> =>
  invoke("skip_update", { version });

// --- App / window (spec 02 §6.7) ---

export const appHydrate = (): Promise<AppSnapshot> => invoke("app_hydrate");

export const showWindow = (): Promise<void> => invoke("show_window");

export const hideWindow = (): Promise<void> => invoke("hide_window");

/**
 * Hide the tray popover window (label `tray_popover`). Matches the Rust command
 * `hide_tray_popover`. Used by the popover panel's Esc / after Settings so the
 * webview dismisses without quitting the app. (Coordinate the exact name with
 * the Rust agent — a mismatch is a one-line rename here.)
 */
export const hideTrayPopover = (): Promise<void> => invoke("hide_tray_popover");

export const quitApp = (): Promise<void> => invoke("quit_app");

// --- CLI on PATH (spec 02 §6.8) ---

export const cliShimStatus = (): Promise<CliShimStatus> =>
  invoke("cli_shim_status");

/**
 * Install the `tunnel-pilot` shim on PATH. `target` forces a directory; omit it
 * to let the backend pick the first writable one (`~/.local/bin`, then
 * `/usr/local/bin`, which prompts for administrator rights).
 */
export const installCliShim = (target?: ShimTarget): Promise<CliShimStatus> =>
  invoke("install_cli_shim", { target: target ?? null });

export const uninstallCliShim = (): Promise<CliShimStatus> =>
  invoke("uninstall_cli_shim");

// --- Canvas host (desktop-only spike; not available in web mode) ---

/** Open (or show) an agent's canvas; an already-loaded canvas is not reloaded. */
export const canvasOpen = (
  agentId: string,
  url: string,
  bounds: CanvasBounds,
): Promise<void> => invoke("canvas_open", { agentId, url, ...bounds });

/**
 * Pre-create an agent's canvas hidden and load its URL in the background
 * (boot pre-warm for previously-ready agents). The next `canvasOpen` shows
 * it without reloading.
 */
export const canvasPrewarm = (agentId: string, url: string): Promise<void> =>
  invoke("canvas_prewarm", { agentId, url });

export const canvasSetBounds = (
  agentId: string,
  bounds: CanvasBounds,
): Promise<void> =>
  invoke("canvas_set_bounds", {
    agentId,
    x: bounds.x,
    y: bounds.y,
    width: bounds.width,
    height: bounds.height,
  });

export const canvasNavigate = (agentId: string, url: string): Promise<void> =>
  invoke("canvas_navigate", { agentId, url });

export const canvasClose = (agentId: string): Promise<void> =>
  invoke("canvas_close", { agentId });

/** Hide all agent canvases without destroying them (kept loaded). */
export const canvasHideAll = (): Promise<void> => invoke("canvas_hide_all");

/** Destroy every agent canvas webview. */
export const canvasCloseAll = (): Promise<void> => invoke("canvas_close_all");

// --- Agents launcher (fork extension; PLAN.md §4) ---

export const listAgents = (): Promise<AgentConfig[]> => invoke("list_agents");

export const createAgent = (input: AgentInput): Promise<AgentConfig> =>
  invoke("create_agent", { input });

export const updateAgent = (
  id: string,
  input: AgentInput,
): Promise<AgentConfig> => invoke("update_agent", { id, input });

export const deleteAgent = (id: string): Promise<void> =>
  invoke("delete_agent", { id });

export const assignAgentGroup = (
  agentId: string,
  groupId: string | null,
): Promise<void> => invoke("assign_agent_group", { agentId, groupId });

/** Connect the agent's tunnel (if any), wait, then probe its health path. */
export const prepareAgent = (id: string): Promise<AgentLaunch> =>
  invoke("prepare_agent", { id });

/** Open a loopback agent URL in the OS default browser. */
export const openAgentUrl = (url: string): Promise<void> =>
  invoke("open_agent_url", { url });

/**
 * Passive activity for the sidebar dots: probes direct / connected-forward
 * agents with a short timeout and never connects a tunnel or saves anything.
 */
export const getAgentActivity = (): Promise<AgentActivityView[]> =>
  invoke("get_agent_activity");
