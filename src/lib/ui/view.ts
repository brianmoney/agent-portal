/**
 * Active destination for the sidebar rail (spec 05 §2). Client-side view switch
 * (Connections / Activity / Settings) with a crossfade in App.svelte. Pure
 * UI-ephemeral state — not part of the Rust-backed data stores.
 */

import { writable } from "svelte/store";

export type ViewId = "agents" | "connections" | "activity" | "settings";

/** Agents is the landing view (PLAN.md §4). */
export const activeView = writable<ViewId>("agents");
