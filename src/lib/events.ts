/**
 * Typed Rust→Frontend event subscriptions (spec 02 §7).
 *
 * Event names mirror the constants in `src-tauri/src/events.rs` exactly. Each
 * `onX` helper wraps the transport's `listen<T>` (Tauri events on desktop, the
 * shared WebSocket in web mode) with the correct payload type and
 * returns the `UnlistenFn`. Stores are the only place that reconcile these
 * payloads into UI state (AGENTS.md §5); M4 wires them up.
 */

import {
  listen,
  onReconnect,
  type EventCallback,
  type UnlistenFn,
} from "./transport";
import type {
  AgentConfig,
  AppSettings,
  CanvasActivity,
  ForwardConfig,
  ForwardStatus,
  HostKeyMismatch,
  LogEntry,
  TunnelGroup,
  TunnelStats,
  UpdateStatus,
  Variable,
} from "./types";

export const EVENTS = {
  tunnelStatus: "tunnel://status",
  tunnelStats: "tunnel://stats",
  logLine: "log://line",
  logCleared: "log://cleared",
  forwardsChanged: "forwards://changed",
  groupsChanged: "groups://changed",
  settingsChanged: "settings://changed",
  variablesChanged: "variables://changed",
  agentsChanged: "agents://changed",
  /** Canvas-reported working/waiting/idle for one agent (DSH watcher). */
  agentsActivity: "agents://activity",
  updateStatus: "update://status",
  updateProgress: "update://progress",
  windowFocus: "window://focus",
  /** Emitted to the `tray_popover` webview on every open (re-hydrate trigger). */
  trayOpened: "tray://opened",
} as const;

// --- Payload types (mirror the Rust emit structs, spec 02 §7) ---

export interface TunnelStatusEvent {
  id: string;
  status: ForwardStatus;
  lastError: string | null;
  /** Set while parked on a refused host key (spec 03 §23). */
  hostKeyMismatch: HostKeyMismatch | null;
  /** A variable the live tunnel uses changed; applies on reconnect (§24). */
  needsReconnect?: boolean;
}

export interface TunnelStatsEvent {
  id: string;
  stats: TunnelStats;
}

export interface UpdateProgressEvent {
  downloaded: number;
  total: number | null;
}

/** Payload of `agents://activity`: one agent's canvas-reported state. */
export interface AgentActivityEvent {
  agentId: string;
  activity: CanvasActivity;
}

// --- Typed subscription helpers ---

export const onTunnelStatus = (
  cb: EventCallback<TunnelStatusEvent>,
): Promise<UnlistenFn> => listen(EVENTS.tunnelStatus, cb);

export const onTunnelStats = (
  cb: EventCallback<TunnelStatsEvent>,
): Promise<UnlistenFn> => listen(EVENTS.tunnelStats, cb);

export const onLogLine = (cb: EventCallback<LogEntry>): Promise<UnlistenFn> =>
  listen(EVENTS.logLine, cb);

export const onLogCleared = (cb: EventCallback<null>): Promise<UnlistenFn> =>
  listen(EVENTS.logCleared, cb);

export const onForwardsChanged = (
  cb: EventCallback<ForwardConfig[]>,
): Promise<UnlistenFn> => listen(EVENTS.forwardsChanged, cb);

export const onGroupsChanged = (
  cb: EventCallback<TunnelGroup[]>,
): Promise<UnlistenFn> => listen(EVENTS.groupsChanged, cb);

export const onVariablesChanged = (
  cb: EventCallback<Variable[]>,
): Promise<UnlistenFn> => listen(EVENTS.variablesChanged, cb);

export const onAgentsChanged = (
  cb: EventCallback<AgentConfig[]>,
): Promise<UnlistenFn> => listen(EVENTS.agentsChanged, cb);

export const onAgentsActivity = (
  cb: EventCallback<AgentActivityEvent>,
): Promise<UnlistenFn> => listen(EVENTS.agentsActivity, cb);

export const onSettingsChanged = (
  cb: EventCallback<AppSettings>,
): Promise<UnlistenFn> => listen(EVENTS.settingsChanged, cb);

export const onUpdateStatus = (
  cb: EventCallback<UpdateStatus>,
): Promise<UnlistenFn> => listen(EVENTS.updateStatus, cb);

export const onUpdateProgress = (
  cb: EventCallback<UpdateProgressEvent>,
): Promise<UnlistenFn> => listen(EVENTS.updateProgress, cb);

export const onWindowFocus = (cb: EventCallback<null>): Promise<UnlistenFn> =>
  listen(EVENTS.windowFocus, cb);

export const onTrayOpened = (cb: EventCallback<null>): Promise<UnlistenFn> =>
  listen(EVENTS.trayOpened, cb);

/**
 * Web mode only: the event socket came back after a gap, so events may have
 * been lost and stores must re-pull a snapshot. Never fires on the desktop.
 */
export const onEventsResumed = (cb: () => void): Promise<UnlistenFn> =>
  Promise.resolve(onReconnect(cb));
