import "./app.css";
import { mount } from "svelte";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import App from "./App.svelte";
import TrayPopover from "./lib/components/TrayPopover.svelte";
import DesktopOnlyNotice from "./lib/components/DesktopOnlyNotice.svelte";
import { hydrateAll, subscribeEvents } from "./lib/hydrate";
import { prewarmReadyAgents } from "./lib/agentWorkspace";
import { isWeb } from "./lib/runtime";
import { initTheme } from "./lib/ui/theme";

const target = document.getElementById("app");
if (!target) {
  throw new Error("#app mount target not found");
}

initTheme();

// Plain browser (e.g. the Vite dev server URL opened in Chrome): Agent Portal
// is desktop-only, so never mount the upstream web-mode admin login here. We
// show a notice pointing at the native app window instead (PLAN.md §1).
if (isWeb) {
  mount(DesktopOnlyNotice, { target });
} else {
  bootDesktop(target);
}

function bootDesktop(target: HTMLElement): void {
  // The tray popover is the SAME index.html loaded into a separate webview
  // window labelled `tray_popover` (contract with the Rust side). Detect it up
  // front so we mount the compact panel instead of the full app.
  let isTrayPopover = false;
  try {
    isTrayPopover = getCurrentWebviewWindow().label === "tray_popover";
  } catch {
    isTrayPopover = false;
  }
  if (isTrayPopover) {
    // The popover window is transparent + rounded; drop the opaque canvas so
    // the panel's own surface/shadow reads as a floating menu.
    document.body.classList.add("popover");
  }

  // Boot (spec 02 §5 / AGENTS §5): the frontend owns no truth. Subscribe every
  // Rust→FE event to its reconciler, then pull a full snapshot.
  // `subscribeEvents` MUST fully register (await) before the first hydrate:
  // otherwise the two race and an event that fires during `app_hydrate`
  // (before the listeners attach) is dropped, leaving a store stale until the
  // next event (F45). Ordered: listeners first, then the snapshot establishes
  // the baseline (last-write-wins — every reconciler is an idempotent set).
  // `window://focus` re-hydrates on re-show (handled in hydrate).
  async function boot(): Promise<void> {
    await subscribeEvents();
    await hydrateAll();
    // Boot pre-warm must run AFTER the first hydrate populates the agents
    // store (App's onMount fired before `hydrateAll` resolved, so it always
    // saw an empty agent list and never pre-warmed anything). Only the main
    // window hosts canvases; the tray popover shares this boot path.
    if (!isTrayPopover) void prewarmReadyAgents();
  }
  void boot();

  mount(isTrayPopover ? TrayPopover : App, { target });
}
