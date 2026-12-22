import { get } from "svelte/store";
import { describe, expect, it, vi, beforeEach } from "vitest";
import type { AgentConfig, AgentLaunch } from "./types";

vi.mock("./runtime", () => ({ isWeb: false }));

const prepareAgent = vi.fn<(id: string) => Promise<AgentLaunch>>();
const openAgentUrl = vi.fn<(url: string) => Promise<void>>();
const getAgentActivity = vi.fn();
const deleteAgent = vi.fn();
vi.mock("./ipc", () => ({
  prepareAgent: (...a: unknown[]) => prepareAgent(...(a as [string])),
  openAgentUrl: (...a: unknown[]) => openAgentUrl(...(a as [string])),
  getAgentActivity: (...a: unknown[]) => getAgentActivity(...a),
  deleteAgent: (...a: unknown[]) => deleteAgent(...a),
}));

const canvasOpen = vi.fn();
const canvasNavigate = vi.fn();
vi.mock("./canvas", () => ({
  canvasHost: {
    open: (...a: unknown[]) => canvasOpen(...a),
    navigate: (...a: unknown[]) => canvasNavigate(...a),
    close: vi.fn(),
    setBounds: vi.fn(),
    hideAll: vi.fn(),
    closeAll: vi.fn(),
  },
}));

import {
  activeAgentId,
  agentActivity,
  agentDot,
  agentLaunchState,
  applyCanvasActivity,
  canvasActivityState,
  launchingAgentIds,
  loadedAgentIds,
  refreshAgentActivity,
  runAgent,
  setCanvasBounds,
  switchToLoadedAgent,
} from "./agentWorkspace";
import type { AgentActivityView } from "./types";

const agentA: AgentConfig = {
  id: "agent-a",
  name: "Agent A",
  kind: "web",
  groupId: null,
  forwardId: "fwd-a",
  url: "http://127.0.0.1:40576/",
  healthPath: "/",
};
const agentB: AgentConfig = {
  id: "agent-b",
  name: "Agent B",
  kind: "web",
  groupId: null,
  forwardId: "fwd-b",
  url: "http://127.0.0.1:40560/",
  healthPath: "/",
};

function launch(over: Partial<AgentLaunch>): AgentLaunch {
  return {
    agentId: "agent-a",
    url: "http://127.0.0.1:40576/",
    tunnelStatus: "connected",
    agentStatus: "ready",
    httpStatus: 200,
    error: null,
    ...over,
  };
}

describe("runAgent launch guard", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    launchingAgentIds.set({});
    agentLaunchState.set({});
    loadedAgentIds.set({});
    activeAgentId.set(null);
    setCanvasBounds({ x: 0, y: 0, width: 800, height: 600 });
    canvasOpen.mockResolvedValue(undefined);
    getAgentActivity.mockResolvedValue([]);
  });

  it("starts a second agent while the first is still preparing", async () => {
    let releaseA!: (v: AgentLaunch) => void;
    prepareAgent.mockImplementation((id: string) =>
      id === agentA.id
        ? new Promise<AgentLaunch>((res) => {
            releaseA = res;
          })
        : Promise.resolve(launch({ agentId: agentB.id, url: agentB.url })),
    );

    const first = runAgent(agentA);
    // First launch is in flight (tunnel connecting + probe pending).
    expect(prepareAgent).toHaveBeenCalledTimes(1);
    expect(get(launchingAgentIds)[agentA.id]).toBe(true);

    // The bug: this click used to be silently dropped by the global guard,
    // so agent B's tunnel never enabled.
    const second = runAgent(agentB);
    expect(prepareAgent).toHaveBeenCalledTimes(2);
    expect(prepareAgent).toHaveBeenLastCalledWith(agentB.id);

    await second;
    expect(get(agentLaunchState)[agentB.id]?.phase).toBe("ready");
    expect(get(launchingAgentIds)[agentA.id]).toBe(true);

    releaseA(launch({ agentId: agentA.id }));
    await first;
    expect(get(agentLaunchState)[agentA.id]?.phase).toBe("ready");
    expect(get(launchingAgentIds)).toEqual({});
  });

  it("drops a repeat click on the same agent while it is launching", async () => {
    let release!: (v: AgentLaunch) => void;
    prepareAgent.mockImplementation(
      () =>
        new Promise<AgentLaunch>((res) => {
          release = res;
        }),
    );

    const first = runAgent(agentA);
    await runAgent(agentA); // duplicate: dropped, no second prepareAgent call
    expect(prepareAgent).toHaveBeenCalledTimes(1);

    release(launch({ agentId: agentA.id }));
    await first;
    expect(get(launchingAgentIds)).toEqual({});

    // After completion the same agent launches again.
    prepareAgent.mockResolvedValue(launch({ agentId: agentA.id }));
    await runAgent(agentA);
    expect(prepareAgent).toHaveBeenCalledTimes(2);
  });
});

describe("switchToLoadedAgent", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    launchingAgentIds.set({});
    agentLaunchState.set({});
    loadedAgentIds.set({});
    activeAgentId.set(null);
    setCanvasBounds({ x: 0, y: 0, width: 800, height: 600 });
    canvasOpen.mockResolvedValue(undefined);
    canvasNavigate.mockResolvedValue(undefined);
    getAgentActivity.mockResolvedValue([]);
  });

  it("shows an already-loaded canvas without re-preparing or reloading", async () => {
    loadedAgentIds.set({ [agentA.id]: true });
    prepareAgent.mockResolvedValue(launch({ agentId: agentA.id }));

    await switchToLoadedAgent(agentA);

    // The bug: switching re-ran prepare_agent (tunnel toggle + probe) and
    // navigated, fully reloading the page. A loaded canvas is show-only.
    expect(prepareAgent).not.toHaveBeenCalled();
    expect(canvasNavigate).not.toHaveBeenCalled();
    expect(canvasOpen).toHaveBeenCalledTimes(1);
    expect(get(activeAgentId)).toBe(agentA.id);
  });

  it("falls back to the full prepare + load for a never-opened agent", async () => {
    prepareAgent.mockResolvedValue(launch({ agentId: agentA.id }));

    await switchToLoadedAgent(agentA);

    expect(prepareAgent).toHaveBeenCalledTimes(1);
    expect(prepareAgent).toHaveBeenCalledWith(agentA.id);
    expect(canvasOpen).toHaveBeenCalledTimes(1);
    expect(get(loadedAgentIds)[agentA.id]).toBe(true);
    expect(get(activeAgentId)).toBe(agentA.id);
  });

  it("forces the full launch (and a pairing navigate) when a pairing link is given", async () => {
    loadedAgentIds.set({ [agentA.id]: true });
    const pairing = "http://127.0.0.1:40576/?token=once";
    prepareAgent.mockResolvedValue(launch({ agentId: agentA.id }));

    await switchToLoadedAgent(agentA, pairing);

    expect(prepareAgent).toHaveBeenCalledTimes(1);
    expect(canvasNavigate).toHaveBeenCalledWith(agentA.id, pairing);
  });
});

// Regression: agentDot returned the "ready" launch phase before the
// working/waiting activity cases, so an opened agent sat on a permanent
// steady green "Ready" and never pulsed/yellowed.
describe("agentDot activity precedence", () => {
  const opened = {
    [agentA.id]: {
      phase: "ready" as const,
      url: agentA.url,
      tunnelStatus: "connected" as const,
      httpStatus: 200,
    },
  };

  function activity(
    status: AgentActivityView["status"],
  ): Record<string, AgentActivityView> {
    return {
      [agentA.id]: { agentId: agentA.id, status, httpStatus: 200, error: null },
    };
  }

  it("pulses green Working… even when the launch phase is ready", () => {
    expect(agentDot(agentA.id, opened, activity("working"), {})).toEqual({
      tone: "green",
      label: "Working…",
      pulse: true,
    });
  });

  it("shows yellow Waiting for you even when the launch phase is ready", () => {
    expect(agentDot(agentA.id, opened, activity("waiting"), {})).toEqual({
      tone: "yellow",
      label: "Waiting for you",
      pulse: false,
    });
  });

  it("keeps plain Ready when reachable and idle", () => {
    expect(agentDot(agentA.id, opened, activity("ready"), {})).toEqual({
      tone: "green",
      label: "Ready",
      pulse: false,
    });
  });

  it("launch-phase failures still win over activity", () => {
    const failed = {
      [agentA.id]: { phase: "unreachable" as const, error: "boom" },
    };
    expect(agentDot(agentA.id, failed, activity("working"), {})).toEqual({
      tone: "red",
      label: "boom",
      pulse: false,
    });
  });
});

// Canvas-reported activity (DSH watcher): folds working/waiting/idle
// into the probed dot entry without touching honest down states.
describe("applyCanvasActivity", () => {
  function seed(status: AgentActivityView["status"]): void {
    agentActivity.set({
      [agentA.id]: { agentId: agentA.id, status, httpStatus: 200, error: null },
    });
  }

  it("refines a reachable agent to working, then waiting, then idle", () => {
    seed("ready");
    applyCanvasActivity({ agentId: agentA.id, activity: "working" });
    expect(get(agentActivity)[agentA.id]?.status).toBe("working");
    applyCanvasActivity({ agentId: agentA.id, activity: "waiting" });
    expect(get(agentActivity)[agentA.id]?.status).toBe("waiting");
    applyCanvasActivity({ agentId: agentA.id, activity: "idle" });
    expect(get(agentActivity)[agentA.id]?.status).toBe("ready");
  });

  it("never overrides tunnel-down / unreachable entries", () => {
    seed("tunnelDown");
    applyCanvasActivity({ agentId: agentA.id, activity: "working" });
    expect(get(agentActivity)[agentA.id]?.status).toBe("tunnelDown");
    seed("unreachable");
    applyCanvasActivity({ agentId: agentA.id, activity: "waiting" });
    expect(get(agentActivity)[agentA.id]?.status).toBe("unreachable");
  });

  it("remembers reports for agents with no probed entry yet (no drop)", () => {
    agentActivity.set({});
    applyCanvasActivity({ agentId: agentA.id, activity: "working" });
    // No probed entry to refine yet, but the report is remembered so the
    // next probe merge applies it instead of losing the event.
    expect(get(agentActivity)).toEqual({});
    expect(get(canvasActivityState)[agentA.id]).toBe("working");
  });

  it("the probed poll merge preserves a live canvas refinement", async () => {
    // Canvas says working; the next 5s probe returns plain ready (the
    // cookie-less probe cannot see session state) — the dot must stay
    // working, not flicker back to steady green.
    applyCanvasActivity({ agentId: agentA.id, activity: "working" });
    getAgentActivity.mockResolvedValue([
      { agentId: agentA.id, status: "ready", httpStatus: 200, error: null },
    ]);
    await refreshAgentActivity();
    expect(get(agentActivity)[agentA.id]?.status).toBe("working");
  });
});
