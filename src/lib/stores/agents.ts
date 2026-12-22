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

/**
 * One-shot "Add agent" request from the left rail's Agents + button. The
 * dialog lives in `AgentsView`, which is only participant while that view is
 * shown — and it is unmounted while a different view is active, so a request
 * made from another view would be missed if the view mounts after we check
 * (it clears the flag before consuming). Storing a nonce + draft payload
 * (like `agentEditRequest`) makes the request survive until the view mounts.
 */
export const agentAddRequested = writable<{ nonce: number } | null>(null);
let addSeq = 0;

/** One-shot "Edit agent" request from the ... button in the left rail's agent list. */
export const agentEditRequest = writable<{
  agentId: string;
  nonce: number;
} | null>(null);
let editSeq = 0;

export function requestAddAgent(): void {
  agentAddRequested.set({ nonce: ++addSeq });
}

export function requestEditAgent(agentId: string): void {
  agentEditRequest.set({ agentId, nonce: ++editSeq });
}

export function applyAgents(list: AgentConfig[]): void {
  agents.set(list);
}
