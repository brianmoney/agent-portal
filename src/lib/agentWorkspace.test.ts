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
  agentLaunchState,
  launchingAgentIds,
  loadedAgentIds,
  runAgent,
  setCanvasBounds,
  switchToLoadedAgent,
} from "./agentWorkspace";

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
