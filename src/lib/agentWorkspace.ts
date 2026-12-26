/**
 * Agent workspace orchestration shared by the global left rail (agent list,
 * activity dots, canvas tools) and the Agents view (stage, cards, pairing bar).
 * One native canvas webview is kept per agent: switching shows/hides an
 * existing webview instead of reloading it. No token or pairing link is ever
 * persisted; a pasted pairing link lives only for the open call in memory.
 */

import { get, writable } from "svelte/store";
import type {
  AgentActivityView,
  AgentConfig,
  CanvasActivity,
  CanvasBounds,
  ForwardStatus,
} from "./types";
import type { AgentActivityEvent } from "./events";
import { canvasHost } from "./canvas";
import { isAndroid, isWeb } from "./runtime";
import { splitAgentUrl } from "./agentUrl";
import { agents } from "./stores/agents";
import {
  deleteAgent,
  getAgentActivity,
  openAgentUrl,
  prepareAgent,
} from "./ipc";

export type AgentLaunchState =
  | { phase: "preparing" }
  | {
      phase: "ready" | "needsSignIn";
      url: string;
      tunnelStatus: ForwardStatus | null;
      httpStatus: number | null;
    }
  | { phase: "unreachable"; error: string };

export type DotTone = "green" | "yellow" | "red" | "gray";
export interface AgentDotInfo {
  tone: DotTone;
  label: string;
  pulse: boolean;
}

const CANVAS_URL_KEY = "agent-portal.canvasUrl";
const READY_KEY = "agent-portal.readyAgents";

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/**
 * Reject if `promise` does not settle within `ms`. The backend bounds its
 * waits (tunnel 15s + probe 5s; Android browser handoff 10s), but a wedged
 * IPC call must never leave the launch spinner running forever — the launch
 * guard would also keep the agent un-clickable until app restart. 30s covers
 * the worst-case backend path (15s tunnel wait + 5s probe + slack).
 */
function withLaunchTimeout<T>(promise: Promise<T>, ms = 30_000): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(
      () => reject(new Error("The agent launch timed out. Try again.")),
      ms,
    );
    promise.then(
      (value) => {
        clearTimeout(timer);
        resolve(value);
      },
      (error) => {
        clearTimeout(timer);
        reject(error);
      },
    );
  });
}

function readReadyAgents(): Record<string, boolean> {
  try {
    const raw = localStorage.getItem(READY_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return {};
    }
    const out: Record<string, boolean> = {};
    for (const [id, value] of Object.entries(parsed)) {
      if (value === true) out[id] = true;
    }
    return out;
  } catch {
    return {};
  }
}

function storeReadyAgents(map: Record<string, boolean>): void {
  try {
    localStorage.setItem(READY_KEY, JSON.stringify(map));
  } catch {
    // Storage is best-effort; dots still clear for this session.
  }
}

/** Non-secret marker: agents whose canvas loaded successfully before. */
export const readyAgents = writable<Record<string, boolean>>(readReadyAgents());

export const agentLaunchState = writable<Record<string, AgentLaunchState>>({});
export const agentActivity = writable<Record<string, AgentActivityView>>({});
/**
 * Latest canvas-reported activity per agent (working/waiting/idle), kept
 * independently of the probed `agentActivity` map. The 5s probe must not
 * erase a live canvas refinement (a cookie-less probe cannot see DSH/
 * OpenCode session state), and a canvas event that arrives before the
 * first probe must not be dropped — `refreshAgentActivity` merges both.
 */
export const canvasActivityState = writable<Record<string, CanvasActivity>>({});
export const activeAgentId = writable<string | null>(null);
/** Per-agent launch guard: each agent runs independently, but a repeat click
 * on the SAME agent while it launches is dropped (no duplicate prepare). */
export const launchingAgentIds = writable<Record<string, boolean>>({});
export const loadedAgentIds = writable<Record<string, boolean>>({});
export const agentLinkBarOpen = writable(false);
export const canvasError = writable("");
export const canvasBounds = writable<CanvasBounds | null>(null);
export const agentCanvasUrl = writable("");

/** One-shot request from the left rail to open/switch to an agent. */
export const pendingAgentOpen = writable<{
  agentId: string;
  nonce: number;
} | null>(null);
let openSeq = 0;

export function requestOpenAgent(agentId: string): void {
  pendingAgentOpen.set({ agentId, nonce: ++openSeq });
}

export function setCanvasBounds(bounds: CanvasBounds | null): void {
  canvasBounds.set(bounds);
}

export function setLaunch(id: string, state: AgentLaunchState): void {
  agentLaunchState.update((map) => ({ ...map, [id]: state }));
}

export function removeLaunch(id: string): void {
  agentLaunchState.update((map) => {
    const next = { ...map };
    delete next[id];
    return next;
  });
}

export function setCanvasUrl(url: string): void {
  agentCanvasUrl.set(url);
  try {
    sessionStorage.setItem(CANVAS_URL_KEY, url);
  } catch {
    // Best-effort.
  }
}

export function markAgentReady(id: string): void {
  readyAgents.update((map) => {
    if (map[id]) return map;
    const next = { ...map, [id]: true };
    storeReadyAgents(next);
    return next;
  });
}

export function clearAgentReady(id: string): void {
  readyAgents.update((map) => {
    if (!map[id]) return map;
    const next = { ...map };
    delete next[id];
    storeReadyAgents(next);
    return next;
  });
}

export function markActiveReady(): void {
  const id = get(activeAgentId);
  if (!id) return;
  const existing = get(agentLaunchState)[id];
  const tunnelStatus =
    existing &&
    existing.phase !== "preparing" &&
    existing.phase !== "unreachable"
      ? existing.tunnelStatus
      : null;
  const httpStatus =
    existing &&
    existing.phase !== "preparing" &&
    existing.phase !== "unreachable"
      ? existing.httpStatus
      : null;
  setLaunch(id, {
    phase: "ready",
    url: get(agentCanvasUrl).trim(),
    tunnelStatus,
    httpStatus,
  });
  agentLinkBarOpen.set(false);
  markAgentReady(id);
}

/**
 * Merge one probed row with the remembered canvas activity: a live
 * `working`/`waiting` canvas report refines a reachable (`ready` /
 * `needsSignIn`) probe, but never overrides an honest down state
 * (tunnel-down / unreachable / connecting).
 */
function mergeCanvasActivity(
  row: AgentActivityView,
  canvas: Record<string, CanvasActivity>,
): AgentActivityView {
  const activity = canvas[row.agentId];
  if (!activity || activity === "idle") return row;
  if (row.status !== "ready" && row.status !== "needsSignIn") return row;
  return { ...row, status: activity };
}

/** Passive activity sample for the rail dots (never connects tunnels). */
export async function refreshAgentActivity(): Promise<void> {
  if (isWeb) return;
  try {
    const rows = await getAgentActivity();
    const canvas = get(canvasActivityState);
    const next: Record<string, AgentActivityView> = {};
    for (const row of rows)
      next[row.agentId] = mergeCanvasActivity(row, canvas);
    agentActivity.set(next);
  } catch {
    // Keep the last sample; dots must never flicker on a transient failure.
  }
}

/**
 * Fold one canvas-reported activity (`agents://activity` event) into the
 * dot store: remember it (so the next 5s probe merge keeps it) and refine
 * the agent's entry immediately. `idle` clears the refinement back to
 * plain reachable. A report for an agent with no probed entry yet is
 * remembered, not dropped — the next probe picks it up.
 */
export function applyCanvasActivity(event: AgentActivityEvent): void {
  const { agentId } = event;
  const activity: CanvasActivity = event.activity;
  canvasActivityState.update((map) => ({ ...map, [agentId]: activity }));
  agentActivity.update((map) => {
    const current = map[agentId];
    if (!current) return map;
    if (
      current.status !== "ready" &&
      current.status !== "needsSignIn" &&
      current.status !== "working" &&
      current.status !== "waiting"
    ) {
      return map;
    }
    const status =
      activity === "working"
        ? "working"
        : activity === "waiting"
          ? "waiting"
          : "ready";
    if (current.status === status) return map;
    return { ...map, [agentId]: { ...current, status } };
  });
}

export function agentDot(
  agentId: string,
  launch: Record<string, AgentLaunchState>,
  activity: Record<string, AgentActivityView>,
  ready: Record<string, boolean>,
): AgentDotInfo {
  const st = launch[agentId];
  const act = activity[agentId];
  if (st?.phase === "preparing") {
    return { tone: "gray", label: "Starting…", pulse: true };
  }
  if (st?.phase === "needsSignIn") {
    return { tone: "yellow", label: "Needs sign-in", pulse: false };
  }
  if (st?.phase === "unreachable") {
    return { tone: "red", label: st.error, pulse: false };
  }
  // Kind-aware activity (working/waiting) outranks the plain "Ready"
  // launch phase: an opened agent must still pulse while it works and
  // go yellow while it waits, not sit on a permanent steady green.
  if (act?.status === "working") {
    return { tone: "green", label: "Working…", pulse: true };
  }
  if (act?.status === "waiting") {
    return { tone: "yellow", label: "Waiting for you", pulse: false };
  }
  if (st?.phase === "ready") {
    return { tone: "green", label: "Ready", pulse: false };
  }
  switch (act?.status) {
    // working/waiting are handled above so they outrank the ready phase.
    case "ready":
      return { tone: "green", label: "Reachable", pulse: false };
    case "needsSignIn":
      // The cookie-less probe gets 401 from DSH/OpenCode even when the
      // webview session is signed in: yellow only until this agent has
      // loaded successfully once (non-secret marker persists).
      return ready[agentId]
        ? { tone: "green", label: "Reachable", pulse: false }
        : { tone: "yellow", label: "May need sign-in", pulse: false };
    case "unreachable":
      return {
        tone: "red",
        label: act.error ?? "Unreachable",
        pulse: false,
      };
    case "tunnelDown":
      return {
        tone: "gray",
        label: act.error ?? "Tunnel disconnected",
        pulse: false,
      };
    case "connecting":
      return {
        tone: "gray",
        label: act.error ?? "Tunnel connecting…",
        pulse: true,
      };
    default:
      return { tone: "gray", label: "Not checked yet", pulse: false };
  }
}

/**
 * Open or switch to an agent's canvas. An existing webview is only shown and
 * repositioned (no reload); a pairing link navigates only an already-loaded
 * webview, otherwise it is the initial load.
 */
async function openCanvasFor(
  id: string,
  openUrl: string,
  baseUrl: string,
  pairingUrl: string | null,
): Promise<boolean> {
  if (!canvasHost) {
    canvasError.set("The canvas is only available in the desktop app.");
    return false;
  }
  const b = get(canvasBounds);
  if (!b) {
    canvasError.set("The canvas pane has no size yet.");
    return false;
  }
  canvasError.set("");
  const alreadyLoaded = get(loadedAgentIds)[id] === true;
  try {
    await canvasHost.open(id, openUrl, b);
    if (alreadyLoaded && pairingUrl) {
      await canvasHost.navigate(id, pairingUrl);
    }
    loadedAgentIds.update((map) => ({ ...map, [id]: true }));
    activeAgentId.set(id);
    setCanvasUrl(baseUrl);
    markAgentReady(id);
    return true;
  } catch (e) {
    canvasError.set(message(e));
    return false;
  }
}

/**
 * Show an already-open canvas for `agent` without touching its tunnel or
 * page: `prepare_agent` is deliberately skipped (a re-prepare would re-probe
 * and, for a forward-backed agent, could toggle the tunnel), and `canvas_open`
 * on an existing webview is show-and-reposition only. Falls back to
 * `runAgent` when the webview was never created or is gone (closed, deleted,
 * or after a window reload / view teardown) — then the full prepare + load
 * path runs. A `pairingUrl` forces the full path so the link is loaded.
 */
export async function switchToLoadedAgent(
  agent: AgentConfig,
  pairingUrl: string | null = null,
): Promise<void> {
  if (get(loadedAgentIds)[agent.id] === true && !pairingUrl) {
    const ok = await openCanvasFor(agent.id, agent.url, agent.url, null);
    if (ok) return;
    // Bounds missing or the show failed: fall through to the full launch,
    // which re-prepares (recreating the webview if it is gone).
  }
  await runAgent(agent, "canvas", pairingUrl);
}

export async function runAgent(
  agent: AgentConfig,
  target: "canvas" | "browser" = "canvas",
  pairingUrl: string | null = null,
): Promise<void> {
  if (get(launchingAgentIds)[agent.id]) return;
  launchingAgentIds.update((m) => ({ ...m, [agent.id]: true }));
  canvasError.set("");
  setLaunch(agent.id, { phase: "preparing" });
  try {
    const res = await withLaunchTimeout(prepareAgent(agent.id));
    if (res.agentStatus === "unreachable") {
      setLaunch(agent.id, {
        phase: "unreachable",
        error: res.error ?? "The agent is unreachable.",
      });
      return;
    }
    // A 401 from the cookie-less health probe does not mean this canvas
    // needs a pairing link: the webview may already hold a signed-in session.
    // Never auto-show the yellow hint/warning; the key tool toggles the bar.
    setLaunch(agent.id, {
      phase: "ready",
      url: res.url,
      tunnelStatus: res.tunnelStatus,
      httpStatus: res.httpStatus,
    });
    const openUrl = pairingUrl ?? res.url;
    if (target === "browser" || isAndroid) {
      agentLinkBarOpen.set(false);
      await withLaunchTimeout(openAgentUrl(openUrl), 15_000);
      markAgentReady(agent.id);
    } else {
      agentLinkBarOpen.set(false);
      await openCanvasFor(agent.id, openUrl, res.url, pairingUrl);
    }
  } catch (e) {
    setLaunch(agent.id, { phase: "unreachable", error: message(e) });
  } finally {
    launchingAgentIds.update((m) => {
      const next = { ...m };
      delete next[agent.id];
      return next;
    });
    void refreshAgentActivity();
  }
}

export function handleAgentSaved(
  agent: AgentConfig,
  pairingUrl: string | null,
): void {
  if (pairingUrl) {
    // "Add & open" / "Save & open": use the one-time pairing link now.
    void runAgent(agent, "canvas", pairingUrl);
  } else {
    void refreshAgentActivity();
  }
}

export function toggleAgentLinkBar(): void {
  agentLinkBarOpen.update((open) => !open);
}

export async function reloadActiveCanvas(): Promise<void> {
  const id = get(activeAgentId);
  if (!canvasHost || !id) return;
  canvasError.set("");
  try {
    const raw = get(agentCanvasUrl).trim();
    const split = splitAgentUrl(raw);
    const url = split.pairing ?? raw;
    await canvasHost.navigate(id, url);
    if (!split.invalid && split.base !== "") setCanvasUrl(split.base);
    markActiveReady();
  } catch (e) {
    canvasError.set(message(e));
  }
}

export async function openActiveInBrowser(): Promise<void> {
  canvasError.set("");
  try {
    const raw = get(agentCanvasUrl).trim();
    const split = splitAgentUrl(raw);
    const url = split.pairing ?? raw;
    await openAgentUrl(url);
    if (!split.invalid && split.base !== "") setCanvasUrl(split.base);
    markActiveReady();
  } catch (e) {
    canvasError.set(message(e));
  }
}

export async function closeActiveCanvas(): Promise<void> {
  if (!canvasHost) return;
  canvasError.set("");
  agentLinkBarOpen.set(false);
  const id = get(activeAgentId);
  try {
    // Destroy the active agent's webview; the other loaded canvases stay
    // hidden-but-alive so switching back to them is instant.
    if (id) await canvasHost.close(id);
    await canvasHost.hideAll();
  } catch (e) {
    canvasError.set(message(e));
  } finally {
    if (id) {
      loadedAgentIds.update((map) => {
        const next = { ...map };
        delete next[id];
        return next;
      });
      canvasActivityState.update((map) => {
        const next = { ...map };
        delete next[id];
        return next;
      });
    }
    activeAgentId.set(null);
  }
}

/**
 * Teardown for the Agents view unmount: HIDE every canvas instead of
 * destroying it. The native webviews are siblings of the webview DOM, so an
 * unmount would otherwise leave them floating over the next view (canvas over
 * Connections); hiding keeps them loaded in the background, so coming back to
 * Agents / switching agents is instant with page state and sign-in intact.
 * `loadedAgentIds` deliberately survives the unmount so the switch fast-path
 * can show (not reload) the webview.
 */
export function teardownAgentCanvases(): void {
  if (canvasHost) void canvasHost.hideAll().catch(() => {});
  activeAgentId.set(null);
  agentLinkBarOpen.set(false);
}

/** Delete an agent: close its canvas, forget its state, remove config. */
export async function removeAgent(agentId: string): Promise<void> {
  const loaded = get(loadedAgentIds)[agentId] === true;
  const active = get(activeAgentId) === agentId;
  if (canvasHost) {
    if (loaded) await canvasHost.close(agentId).catch(() => {});
    if (active) await canvasHost.hideAll().catch(() => {});
  }
  if (active) {
    activeAgentId.set(null);
    agentLinkBarOpen.set(false);
  }
  if (loaded) {
    loadedAgentIds.update((map) => {
      const next = { ...map };
      delete next[agentId];
      return next;
    });
  }
  clearAgentReady(agentId);
  removeLaunch(agentId);
  canvasActivityState.update((map) => {
    const next = { ...map };
    delete next[agentId];
    return next;
  });
  await deleteAgent(agentId);
  void refreshAgentActivity();
}

/**
 * Which previously-ready agents to pre-warm on boot: agents with a persisted
 * `readyAgents` marker whose saved URL is a plain loopback/tailnet base (never
 * a pairing link — those are run-time only). Pure + testable: the ordered
 * result lists agent ids ready for a hidden background load. Ordering keeps
 * config order so pre-warm is deterministic.
 */
export function pickPrewarmAgents(
  all: AgentConfig[],
  ready: Record<string, boolean>,
  activity: Record<string, AgentActivityView>,
): string[] {
  const out: string[] = [];
  for (const agent of all) {
    if (ready[agent.id] !== true) continue;
    // Only pre-warm an agent that answers the passive probe right now. A
    // forward-backed agent whose tunnel is down at boot (or any unreachable
    // agent) would otherwise background-load a connection-refused error page,
    // and the show-only open path would keep displaying that error page
    // instead of loading once the tunnel is up.
    const status = activity[agent.id]?.status;
    if (status !== "ready" && status !== "needsSignIn") continue;
    // Strip any query/fragment defensively: a saved base URL never carries
    // one, and a pairing link must never be re-loaded from storage.
    let parsed: URL;
    try {
      parsed = new URL(agent.url);
    } catch {
      continue;
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") continue;
    if (parsed.search || parsed.hash) continue;
    out.push(agent.id);
  }
  return out;
}

/**
 * Pre-warm the canvases of previously-ready agents (hidden, background) so
 * switching to any of them is instant. Best-effort and one-shot per boot:
 * failures leave the agent un-warmed (the normal prepare+load path runs on
 * click). Runs sequentially to avoid a WebView2 creation storm. Call it after
 * the first hydrate has populated the agents store (see `main.ts` boot); it
 * samples reachability first so only answering agents are loaded.
 */
export async function prewarmReadyAgents(): Promise<void> {
  if (!canvasHost) return;
  // Sample reachability first so only answering agents are background-loaded
  // (see pickPrewarmAgents). A failed probe leaves the map empty, which
  // simply skips pre-warming — the normal prepare+load path still runs.
  await refreshAgentActivity();
  const ids = pickPrewarmAgents(
    get(agents),
    get(readyAgents),
    get(agentActivity),
  );
  for (const id of ids) {
    const agent = findAgent(id);
    if (!agent) continue;
    try {
      await canvasHost.prewarm(agent.id, agent.url);
      loadedAgentIds.update((m) => ({ ...m, [id]: true }));
    } catch {
      // Best-effort: the agent stays un-warmed and loads on click.
    }
  }
}

/** Find an agent by id in the hydrated store (for rail-initiated opens). */
export function findAgent(agentId: string): AgentConfig | null {
  return get(agents).find((a) => a.id === agentId) ?? null;
}

/**
 * Return from a canvas to the agent list (cards). Clicking "Agents" in the left
 * menu while already on Agents shows the list of configured agents (with Add);
 * loaded canvases are hidden, not destroyed, so selecting one again is instant.
 */
export function showAgentList(): void {
  if (canvasHost) void canvasHost.hideAll().catch(() => {});
  activeAgentId.set(null);
  agentLinkBarOpen.set(false);
}

/**
 * Hide any visible agent canvas so a dialog opened over the Agents view is
 * actually visible. Native child webviews sit above the portal DOM (sibling
 * webviews), so a modal rendered in the main webview would otherwise sit
 * *under* the canvas and look dead. The webviews stay loaded (no reload);
 * closing the dialog re-shows the active one. No-op when nothing is open.
 */
export function hideCanvasesForDialog(): void {
  if (!canvasHost) return;
  if (get(activeAgentId)) void canvasHost.hideAll().catch(() => {});
}

/** Re-show the active agent's canvas after its edit dialog closed. */
export function reshowActiveCanvas(): void {
  const id = get(activeAgentId);
  if (!canvasHost || !id) return;
  const b = get(canvasBounds);
  if (!b) return;
  if (get(loadedAgentIds)[id] !== true) return;
  void canvasHost.open(id, get(agentCanvasUrl), b).catch(() => {});
}
