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
  CanvasBounds,
  ForwardStatus,
} from "./types";
import { canvasHost } from "./canvas";
import { isWeb } from "./runtime";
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
export const activeAgentId = writable<string | null>(null);
export const launchingAgentId = writable<string | null>(null);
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

/** Passive activity sample for the rail dots (never connects tunnels). */
export async function refreshAgentActivity(): Promise<void> {
  if (isWeb) return;
  try {
    const rows = await getAgentActivity();
    const next: Record<string, AgentActivityView> = {};
    for (const row of rows) next[row.agentId] = row;
    agentActivity.set(next);
  } catch {
    // Keep the last sample; dots must never flicker on a transient failure.
  }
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
  if (st?.phase === "ready") {
    return { tone: "green", label: "Ready", pulse: false };
  }
  switch (act?.status) {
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

export async function runAgent(
  agent: AgentConfig,
  target: "canvas" | "browser" = "canvas",
  pairingUrl: string | null = null,
): Promise<void> {
  if (get(launchingAgentId) !== null) return;
  launchingAgentId.set(agent.id);
  canvasError.set("");
  setLaunch(agent.id, { phase: "preparing" });
  try {
    const res = await prepareAgent(agent.id);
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
    if (target === "browser") {
      await openAgentUrl(openUrl);
      markAgentReady(agent.id);
    } else {
      agentLinkBarOpen.set(false);
      await openCanvasFor(agent.id, openUrl, res.url, pairingUrl);
    }
  } catch (e) {
    setLaunch(agent.id, { phase: "unreachable", error: message(e) });
  } finally {
    launchingAgentId.set(null);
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
    }
    activeAgentId.set(null);
  }
}

/** Teardown for the Agents view unmount: close every canvas and reset the
 * active-canvas state (loaded agents will be created fresh next time). */
export function teardownAgentCanvases(): void {
  if (canvasHost) void canvasHost.closeAll().catch(() => {});
  loadedAgentIds.set({});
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
  await deleteAgent(agentId);
  void refreshAgentActivity();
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
