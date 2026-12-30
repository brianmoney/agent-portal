/**
 * Window-control helpers for the custom Windows title bar (spec 05 §3).
 *
 * Tauri-free at import time: `@tauri-apps/api/window` is only loaded
 * dynamically from a non-web host, so the browser bundle stays independent of
 * Tauri. Action helpers are fire-and-forget and swallow/log errors, so a
 * missing capability or a closing window never surfaces as an unhandled
 * rejection.
 */

import type { Window } from "@tauri-apps/api/window";
import { isWeb } from "../runtime";

async function currentWindow(): Promise<Window | null> {
  if (isWeb) return null;
  try {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    return getCurrentWindow();
  } catch (err) {
    console.warn("window controls unavailable", err);
    return null;
  }
}

async function run(action: (win: Window) => Promise<void>): Promise<void> {
  const win = await currentWindow();
  if (win === null) return;
  try {
    await action(win);
  } catch (err) {
    console.warn("window control action failed", err);
  }
}

/** Minimize the current window (custom title bar button). */
export function minimizeWindow(): void {
  void run((win) => win.minimize());
}

/** Toggle maximize/restore on the current window (custom title bar button). */
export function toggleMaximizeWindow(): void {
  void run((win) => win.toggleMaximize());
}

/** Close the current window (routes through the app hide-on-close handler). */
export function closeWindow(): void {
  void run((win) => win.close());
}

/**
 * Report the window's initial maximized state and keep it in sync across
 * resizes. Returns an unlisten cleanup; import/API failures resolve to a no-op
 * cleanup so callers never have to guard the Tauri side.
 */
export async function trackMaximized(
  onChange: (max: boolean) => void,
): Promise<() => void> {
  const win = await currentWindow();
  if (win === null) return () => {};

  let active = true;
  let unlisten: (() => void) | null = null;

  const report = async (): Promise<void> => {
    try {
      const max = await win.isMaximized();
      if (active) onChange(max);
    } catch (err) {
      console.warn("reading maximized state failed", err);
    }
  };

  try {
    unlisten = await win.onResized(() => {
      void report();
    });
  } catch (err) {
    console.warn("subscribing to window resize failed", err);
  }

  await report();

  return () => {
    active = false;
    if (unlisten !== null) {
      try {
        unlisten();
      } catch (err) {
        console.warn("unsubscribing from window resize failed", err);
      }
      unlisten = null;
    }
  };
}
