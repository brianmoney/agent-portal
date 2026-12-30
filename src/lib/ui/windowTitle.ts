/**
 * Window-title helpers for the app shell.
 *
 * The title names the open agent so the OS taskbar / window switcher shows
 * which agent is in the canvas; with no active agent it stays the app name.
 */

import { isWeb } from "../runtime";

export const APP_TITLE = "Agent Portal";

/** Format the window title for the active agent (null/blank => plain app name). */
export function appWindowTitle(agentName: string | null | undefined): string {
  const name = agentName?.trim();
  return name ? `${APP_TITLE} — ${name}` : APP_TITLE;
}

let windowApi: Promise<typeof import("@tauri-apps/api/window")> | null = null;

/**
 * Set the document title immediately (browser tab / custom chrome) and
 * best-effort sync the native window title on desktop. The native call is
 * guarded by a document.title check so fast agent switches never let an older
 * async import overwrite the newest title. Web builds skip Tauri entirely.
 */
export function setWindowTitle(title: string): void {
  document.title = title;
  if (isWeb) return;
  const api = (windowApi ??= import("@tauri-apps/api/window"));
  void api
    .then(({ getCurrentWindow }) => {
      if (document.title !== title) return;
      return getCurrentWindow().setTitle(title);
    })
    .catch(() => {
      // Native title sync is cosmetic; document.title stays correct.
    });
}
