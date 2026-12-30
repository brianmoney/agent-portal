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

/** Group ids in display order: persisted `order`, then name. */
export function orderedGroupIds(groups: TunnelGroup[]): string[] {
  return [...groups]
    .sort((a, b) => a.order - b.order || a.name.localeCompare(b.name))
    .map((g) => g.id);
}

/**
 * Move `draggedId` immediately before (default) or after `targetId`.
 * Missing ids or a no-op move return a copy of `ids` unchanged.
 */
export function moveIdTo(
  ids: string[],
  draggedId: string,
  targetId: string,
  position: "before" | "after" = "before",
): string[] {
  if (draggedId === targetId) return [...ids];
  const from = ids.indexOf(draggedId);
  if (from === -1 || ids.indexOf(targetId) === -1) return [...ids];
  const next = [...ids];
  next.splice(from, 1);
  const target = next.indexOf(targetId);
  next.splice(position === "after" ? target + 1 : target, 0, draggedId);
  return next;
}

/**
 * Swap the positions of `aId` and `bId`. Equal or missing ids return a copy
 * of `ids` unchanged.
 */
export function swapIds(ids: string[], aId: string, bId: string): string[] {
  const a = ids.indexOf(aId);
  const b = ids.indexOf(bId);
  if (aId === bId || a === -1 || b === -1) return [...ids];
  const next = [...ids];
  next[a] = ids[b];
  next[b] = ids[a];
  return next;
}

/** Lowercase filler words skipped when picking monogram letters. */
const MONOGRAM_SKIP = new Set([
  "a",
  "an",
  "the",
  "of",
  "on",
  "in",
  "to",
  "at",
  "by",
  "for",
  "and",
  "or",
  "my",
]);

/**
 * One- or two-letter identity for the collapsed (icon-only) rail tile.
 * Takes the first letter of the first two "significant" words — acronyms
 * and capitalised words count in their own right ("DSH — knowledge-forge"
 * → "DK", "KF TikTok Marketing" → "KT"); common lowercase connectors
 * ("a", "the", "of", …) are skipped ("the big one" → "BO"). Falls back to
 * the kind initial (D/O/W) when nothing usable remains.
 */
export function agentMonogram(
  agent: Pick<AgentConfig, "name" | "kind">,
): string {
  const kindInitial =
    agent.kind === "dsh" ? "D" : agent.kind === "opencode" ? "O" : "W";
  const words = agent.name.split(/[^A-Za-z0-9]+/).filter((w) => w.length > 0);
  const significant = words.filter(
    (w) =>
      !MONOGRAM_SKIP.has(w.toLowerCase()) &&
      (w.length >= 2 || /[A-Z0-9]/.test(w[0] ?? "") || /[A-Z]/.test(w)),
  );
  const nonStopwords = words.filter((w) => !MONOGRAM_SKIP.has(w.toLowerCase()));
  const pool =
    significant.length > 0
      ? significant
      : nonStopwords.length > 0
        ? nonStopwords
        : words;
  const initials = pool
    .slice(0, 2)
    .map((w) => (w[0] ?? "").toUpperCase())
    .filter((c) => c.length > 0);
  const joined = initials.join("");
  return joined.length > 0 ? joined : kindInitial;
}
