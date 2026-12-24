/**
 * Canvas host contract: the frontend asks the host to show an agent's web UI in
 * a native webview. Desktop implements it today through Tauri child-webview
 * commands (one webview per agent; switching shows/hides instead of reloading);
 * a future Android app implements the same interface with system WebViews.
 * Components talk to this interface, never to Tauri webview APIs.
 *
 * `null` in web mode (no browser portal; see PLAN.md).
 */

import {
  canvasClose,
  canvasCloseAll,
  canvasHideAll,
  canvasNavigate,
  canvasOpen,
  canvasPrewarm,
  canvasSetBounds,
} from "./ipc";
import { isAndroid, isWeb } from "./runtime";
import type { CanvasBounds } from "./types";

export interface CanvasHost {
  /**
   * Create the agent's canvas the first time and load `url`; if this agent
   * already has a loaded canvas, show it and update its bounds WITHOUT
   * navigating/reloading it.
   */
  open(agentId: string, url: string, bounds: CanvasBounds): Promise<void>;
  /**
   * Pre-create (hidden) and load an agent's canvas in the background so a
   * later `open` is show-only. Boot pre-warm for previously-ready agents.
   */
  prewarm(agentId: string, url: string): Promise<void>;
  /** Move/resize an agent's canvas as the host layout changes. */
  setBounds(agentId: string, bounds: CanvasBounds): Promise<void>;
  /** Explicitly load a URL in the agent's canvas (Reload / pairing link). */
  navigate(agentId: string, url: string): Promise<void>;
  /** Destroy one agent's canvas webview. */
  close(agentId: string): Promise<void>;
  /** Hide all agent canvases without destroying them (kept loaded). */
  hideAll(): Promise<void>;
  /** Destroy every agent canvas webview. */
  closeAll(): Promise<void>;
}

export const canvasHost: CanvasHost | null =
  isWeb || isAndroid
    ? null
    : {
        open: (agentId, url, bounds) => canvasOpen(agentId, url, bounds),
        prewarm: (agentId, url) => canvasPrewarm(agentId, url),
        setBounds: (agentId, bounds) => canvasSetBounds(agentId, bounds),
        navigate: (agentId, url) => canvasNavigate(agentId, url),
        close: (agentId) => canvasClose(agentId),
        hideAll: () => canvasHideAll(),
        closeAll: () => canvasCloseAll(),
      };
