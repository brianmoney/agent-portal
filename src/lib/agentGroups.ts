/**
 * Group agent lists by the shared tunnel groups (PLAN.md §4; same groups as
 * Connections). Agents with an unknown/absent groupId fall into the Ungrouped
 * section; groups keep their persisted `order`, and `collapsed` drives the
 * shared expand/collapse state.
 */
import type { AgentConfig, TunnelGroup } from "./types";

export interface AgentGroupSection {
  group: TunnelGroup | null;
  agents: AgentConfig[];
}

export function groupAgentSections(
  agents: AgentConfig[],
  groups: TunnelGroup[],
): AgentGroupSection[] {
  const known = new Set(groups.map((g) => g.id));
  const sorted = [...groups].sort(
    (a, b) => a.order - b.order || a.name.localeCompare(b.name),
  );
  if (sorted.length === 0) {
    return [{ group: null, agents }];
  }
  const sections: AgentGroupSection[] = sorted.map((group) => ({
    group,
    agents: agents.filter((a) => a.groupId === group.id),
  }));
  const ungrouped = agents.filter(
    (a) => a.groupId === null || !known.has(a.groupId),
  );
  if (ungrouped.length > 0) {
    sections.push({ group: null, agents: ungrouped });
  }
  return sections;
}

/** Flatten grouped sections in display order. */
export function agentsInOrder(sections: AgentGroupSection[]): AgentConfig[] {
  return sections.flatMap((section) => section.agents);
}
