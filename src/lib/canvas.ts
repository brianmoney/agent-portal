/**
 * Canvas host contract: the frontend asks the host to show an agent's web UI in
 * a native webview. Desktop implements it today through Tauri child-webview
 * commands; a future Android app implements the same interface with a system
 * WebView. Components talk to this interface, never to Tauri webview APIs.
 *
 * `null` in web mode (no browser portal; see PLAN.md).
 */

import {
  canvasClose,
  canvasNavigate,
  canvasOpen,
  canvasSetBounds,
} from "./ipc";
import { isWeb } from "./runtime";
import type { CanvasBounds } from "./types";

export interface CanvasHost {
  /** Create/replace the canvas webview at the given bounds and load `url`. */
  open(url: string, bounds: CanvasBounds): Promise<void>;
  /** Move/resize the canvas webview as the host layout changes. */
  setBounds(bounds: CanvasBounds): Promise<void>;
  /** Load a new URL in the existing canvas (reload or pasted sign-in link). */
  navigate(url: string): Promise<void>;
  /** Destroy the canvas webview. */
  close(): Promise<void>;
}

export const canvasHost: CanvasHost | null = isWeb
  ? null
  : {
      open: (url, bounds) => canvasOpen(url, bounds),
      setBounds: (bounds) => canvasSetBounds(bounds),
      navigate: (url) => canvasNavigate(url),
      close: () => canvasClose(),
    };
