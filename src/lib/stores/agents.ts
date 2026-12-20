/**
 * Agents store — read-through mirror of Rust `AppState.agents` (PLAN.md §4).
 * Reconciled from `agents://changed` and the `app_hydrate` snapshot; never
 * authoritative on the frontend.
 */

import { writable } from "svelte/store";
import type { AgentConfig, AgentInput } from "../types";

export const agents = writable<AgentConfig[]>([]);

/** One-shot draft set by a Connections row's "Create agent…" action; the
 * Agents view opens its New agent dialog from it and clears it. */
export const agentDraft = writable<AgentInput | null>(null);

/** One-shot "Add agent" request from the left rail's Agents + button. */
export const agentAddRequested = writable(false);

/** One-shot "Edit agent" request from the ... button in the left rail's agent list. */
export const agentEditRequest = writable<{
  agentId: string;
  nonce: number;
} | null>(null);
let editSeq = 0;

export function requestAddAgent(): void {
  agentAddRequested.set(true);
}

export function requestEditAgent(agentId: string): void {
  agentEditRequest.set({ agentId, nonce: ++editSeq });
}

export function applyAgents(list: AgentConfig[]): void {
  agents.set(list);
}
