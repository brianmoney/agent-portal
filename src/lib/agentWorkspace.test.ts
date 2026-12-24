import { get } from "svelte/store";
import { describe, expect, it, vi, beforeEach } from "vitest";
import type { AgentConfig, AgentLaunch } from "./types";

vi.mock("./runtime", () => ({ isWeb: false, isAndroid: false }));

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
const canvasPrewarm = vi.fn();
vi.mock("./canvas", () => ({
  canvasHost: {
    open: (...a: unknown[]) => canvasOpen(...a),
    prewarm: (...a: unknown[]) => canvasPrewarm(...a),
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
  pickPrewarmAgents,
  prewarmReadyAgents,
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

// Boot pre-warm: previously-ready agents get a hidden background load so a
// later switch is show-only; anything else (never-loaded, bad URL, a URL
// carrying a query/fragment — i.e. a pairing link shape) is skipped.
describe("prewarmReadyAgents / pickPrewarmAgents", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    loadedAgentIds.set({});
    activeAgentId.set(null);
    agentActivity.set({});
    canvasPrewarm.mockResolvedValue(undefined);
  });

  function row(
    agentId: string,
    status: AgentActivityView["status"],
  ): AgentActivityView {
    return { agentId, status, httpStatus: 200, error: null };
  }

  it("picks only reachable ready agents with clean http(s) base URLs, in order", () => {
    const pairLinked: AgentConfig = {
      ...agentB,
      id: "agent-c",
      url: "http://127.0.0.1:40560/?token=once",
    };
    const badScheme: AgentConfig = {
      ...agentB,
      id: "agent-d",
      url: "ftp://127.0.0.1:21/",
    };
    const down: AgentConfig = {
      ...agentB,
      id: "agent-e",
      url: "http://127.0.0.1:40565/",
    };
    const all = [agentA, agentB, pairLinked, badScheme, down];
    const ready = {
      [agentA.id]: true,
      [pairLinked.id]: true,
      [badScheme.id]: true,
      [down.id]: true,
    };
    const activity = {
      [agentA.id]: row(agentA.id, "ready"),
      [pairLinked.id]: row(pairLinked.id, "needsSignIn"),
      [badScheme.id]: row(badScheme.id, "ready"),
      [down.id]: row(down.id, "tunnelDown"),
    };
    // agentB was never marked ready; pairLinked carries a query (pairing
    // link), badScheme is not http(s), and down is unreachable (tunnel down)
    // — all skipped. needsSignIn still counts as reachable (cookie-less 401).
    expect(pickPrewarmAgents(all, ready, activity)).toEqual([agentA.id]);
  });

  it("prewarms each picked agent and marks it loaded without navigating", async () => {
    const { agents } = await import("./stores/agents");
    const { readyAgents } = await import("./agentWorkspace");
    agents.set([agentA, agentB]);
    readyAgents.set({ [agentA.id]: true });
    getAgentActivity.mockResolvedValue([row(agentA.id, "ready")]);

    await prewarmReadyAgents();

    expect(canvasPrewarm).toHaveBeenCalledTimes(1);
    expect(canvasPrewarm).toHaveBeenCalledWith(agentA.id, agentA.url);
    expect(get(loadedAgentIds)[agentA.id]).toBe(true);
    expect(get(loadedAgentIds)[agentB.id]).toBeUndefined();
    expect(get(activeAgentId)).toBeNull();
  });

  it("skips a ready agent that is unreachable at boot (tunnel still down)", async () => {
    const { agents } = await import("./stores/agents");
    const { readyAgents } = await import("./agentWorkspace");
    agents.set([agentA]);
    readyAgents.set({ [agentA.id]: true });
    getAgentActivity.mockResolvedValue([row(agentA.id, "tunnelDown")]);

    await prewarmReadyAgents();

    expect(canvasPrewarm).not.toHaveBeenCalled();
    expect(get(loadedAgentIds)[agentA.id]).toBeUndefined();
  });

  it("swallows prewarm failures (agent stays un-warmed)", async () => {
    const { agents } = await import("./stores/agents");
    const { readyAgents } = await import("./agentWorkspace");
    agents.set([agentA]);
    readyAgents.set({ [agentA.id]: true });
    getAgentActivity.mockResolvedValue([row(agentA.id, "ready")]);
    canvasPrewarm.mockRejectedValue(new Error("down"));

    await prewarmReadyAgents();

    expect(get(loadedAgentIds)[agentA.id]).toBeUndefined();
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
