import { describe, expect, it } from "vitest";
import {
  agentMonogram,
  agentsInOrder,
  groupAgentSections,
  moveIdTo,
  orderedGroupIds,
  swapIds,
} from "./agentGroups";
import type { AgentConfig, TunnelGroup } from "./types";

function group(
  id: string,
  name: string,
  order: number,
  collapsed = false,
): TunnelGroup {
  return { id, name, color: null, order, collapsed };
}

function agent(id: string, name: string, groupId: string | null): AgentConfig {
  return {
    id,
    name,
    kind: "web",
    groupId,
    forwardId: null,
    url: "http://127.0.0.1:43080/",
    healthPath: "/",
  };
}

describe("groupAgentSections", () => {
  it("orders agents into shared groups, with unknown/ungrouped last", () => {
    const groups = [group("b", "Work", 1), group("a", "Home", 0)];
    const agents = [
      agent("3", "Ungrouped", null),
      agent("1", "Alpha", "a"),
      agent("2", "Beta", "b"),
      agent("4", "Dangling", "gone"),
    ];
    const sections = groupAgentSections(agents, groups);
    expect(sections.map((s) => s.group?.name ?? "Ungrouped")).toEqual([
      "Home",
      "Work",
      "Ungrouped",
    ]);
    expect(sections[0].agents.map((a) => a.id)).toEqual(["1"]);
    expect(sections[1].agents.map((a) => a.id)).toEqual(["2"]);
    expect(sections[2].agents.map((a) => a.id)).toEqual(["3", "4"]);
    expect(agentsInOrder(sections).map((a) => a.id)).toEqual([
      "1",
      "2",
      "3",
      "4",
    ]);
  });

  it("keeps empty shared groups and keeps collapsed state on the group", () => {
    const sections = groupAgentSections(
      [agent("1", "Alpha", "a")],
      [group("a", "Home", 0), group("b", "Work", 1, true)],
    );
    expect(sections).toHaveLength(2);
    expect(sections[1].agents).toEqual([]);
    expect(sections[1].group?.collapsed).toBe(true);
  });

  it("returns one flat ungrouped section when there are no groups", () => {
    const agents = [agent("1", "Alpha", null), agent("2", "Beta", null)];
    const sections = groupAgentSections(agents, []);
    expect(sections).toHaveLength(1);
    expect(sections[0].group).toBeNull();
    expect(sections[0].agents).toHaveLength(2);
  });

  it("derives monograms: acronyms and separators count, connectors skip", () => {
    const named = (name: string, kind: AgentConfig["kind"] = "web") => ({
      name,
      kind,
    });
    // The app's real naming shapes.
    expect(agentMonogram(named("DSH — knowledge-forge", "dsh"))).toBe("DK");
    expect(agentMonogram(named("KF TikTok Marketing"))).toBe("KT");
    expect(agentMonogram(named("KF Admin UI"))).toBe("KA");
    // Single-word and single-letter names.
    expect(agentMonogram(named("Ohmydsh"))).toBe("O");
    expect(agentMonogram(named("a"))).toBe("A");
    // Short lowercase connectors are skipped; later words still count.
    expect(agentMonogram(named("the big one"))).toBe("BO");
    expect(agentMonogram(named("my ai box"))).toBe("AB");
    // Digits are significant; mixed case uppercases.
    expect(agentMonogram(named("43080 dsh", "dsh"))).toBe("4D");
    expect(agentMonogram(named("opencode", "opencode"))).toBe("O");
    // Empty / punctuation-only names fall back to the kind initial.
    expect(agentMonogram(named("", "dsh"))).toBe("D");
    expect(agentMonogram(named("— —", "web"))).toBe("W");
    expect(agentMonogram(named("  ", "opencode"))).toBe("O");
  });

  it("omits the Ungrouped section when every agent is in a shared group", () => {
    const sections = groupAgentSections(
      [agent("1", "Alpha", "a")],
      [group("a", "Home", 0)],
    );
    expect(sections.map((s) => s.group?.name ?? "Ungrouped")).toEqual(["Home"]);
  });
});

describe("orderedGroupIds", () => {
  it("sorts by order, breaking ties on name", () => {
    const groups = [
      group("g3", "Work", 1),
      group("g2", "Beta", 0),
      group("g1", "Alpha", 0),
      group("g4", "Home", -1),
    ];
    expect(orderedGroupIds(groups)).toEqual(["g4", "g1", "g2", "g3"]);
  });

  it("returns a new array without mutating the input", () => {
    const groups = [group("b", "Beta", 1), group("a", "Alpha", 0)];
    const ids = orderedGroupIds(groups);
    expect(ids).toEqual(["a", "b"]);
    expect(groups.map((g) => g.id)).toEqual(["b", "a"]);
    expect(orderedGroupIds([])).toEqual([]);
  });
});

describe("moveIdTo", () => {
  it("moves an id before a later target", () => {
    expect(moveIdTo(["a", "b", "c", "d"], "a", "c")).toEqual([
      "b",
      "a",
      "c",
      "d",
    ]);
  });

  it("moves an id before an earlier target", () => {
    expect(moveIdTo(["a", "b", "c", "d"], "d", "b")).toEqual([
      "a",
      "d",
      "b",
      "c",
    ]);
  });

  it("moves to the end when the target is last", () => {
    expect(moveIdTo(["a", "b", "c", "d"], "a", "d")).toEqual([
      "b",
      "c",
      "a",
      "d",
    ]);
  });

  it("returns an unchanged copy for a no-op or missing ids", () => {
    const ids = ["a", "b", "c"];
    const same = moveIdTo(ids, "b", "b");
    expect(same).toEqual(["a", "b", "c"]);
    expect(same).not.toBe(ids);
    expect(moveIdTo(ids, "x", "b")).toEqual(["a", "b", "c"]);
    expect(moveIdTo(ids, "a", "x")).toEqual(["a", "b", "c"]);
    expect(moveIdTo(ids, "x", "y")).toEqual(["a", "b", "c"]);
    expect(ids).toEqual(["a", "b", "c"]);
  });

  it("does not mutate the input when moving", () => {
    const ids = ["a", "b", "c"];
    const next = moveIdTo(ids, "c", "a");
    expect(next).toEqual(["c", "a", "b"]);
    expect(ids).toEqual(["a", "b", "c"]);
  });

  it("places after the target when asked (including at the end)", () => {
    expect(moveIdTo(["a", "b", "c", "d"], "a", "c", "after")).toEqual([
      "b",
      "c",
      "a",
      "d",
    ]);
    expect(moveIdTo(["a", "b", "c", "d"], "d", "b", "after")).toEqual([
      "a",
      "b",
      "d",
      "c",
    ]);
    expect(moveIdTo(["a", "b", "c"], "a", "c", "after")).toEqual([
      "b",
      "c",
      "a",
    ]);
  });
});

describe("swapIds", () => {
  it("swaps the two positions", () => {
    expect(swapIds(["a", "b", "c"], "a", "c")).toEqual(["c", "b", "a"]);
    expect(swapIds(["a", "b", "c"], "b", "c")).toEqual(["a", "c", "b"]);
  });

  it("returns an unchanged copy when ids are equal or missing", () => {
    const ids = ["a", "b", "c"];
    const same = swapIds(ids, "b", "b");
    expect(same).toEqual(["a", "b", "c"]);
    expect(same).not.toBe(ids);
    expect(swapIds(ids, "x", "b")).toEqual(["a", "b", "c"]);
    expect(swapIds(ids, "a", "x")).toEqual(["a", "b", "c"]);
    expect(ids).toEqual(["a", "b", "c"]);
  });

  it("does not mutate the input when swapping", () => {
    const ids = ["a", "b", "c"];
    const next = swapIds(ids, "a", "b");
    expect(next).toEqual(["b", "a", "c"]);
    expect(ids).toEqual(["a", "b", "c"]);
  });
});
