import { describe, expect, it } from "vitest";
import {
  agentMonogram,
  agentsInOrder,
  groupAgentSections,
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
