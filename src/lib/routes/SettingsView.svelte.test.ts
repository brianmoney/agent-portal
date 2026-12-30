// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen, fireEvent, within } from "@testing-library/svelte";
import { get } from "svelte/store";
import type { AppSettings, CliShimStatus, UpdateStatus } from "../types";
import { settings } from "../stores/settings";
import { importMode } from "../stores/backup";
import { updateStatus, updateProgress } from "../stores/updater";
import { activeView } from "../ui/view";
import { toasts } from "../ui/toast";
import { variables } from "../stores/variables";

// Control the effective theme so the OLED toggle can be enabled (it is disabled
// in light mode). `vi.mock` is hoisted above imports, so the store is built in a
// `vi.hoisted` block (a minimal Svelte-store contract — no outer refs allowed).
const themeMock = vi.hoisted(() => {
  let value: "light" | "dark" = "dark";
  const subs = new Set<(v: "light" | "dark") => void>();
  return {
    effectiveTheme: {
      subscribe(fn: (v: "light" | "dark") => void): () => void {
        subs.add(fn);
        fn(value);
        return () => subs.delete(fn);
      },
      set(v: "light" | "dark"): void {
        value = v;
        subs.forEach((f) => f(value));
      },
    },
  };
});
vi.mock("../ui/theme", () => ({ effectiveTheme: themeMock.effectiveTheme }));

// `vi.mock` factories are hoisted, so the default shim status must be too.
const { UNSUPPORTED_SHIM } = vi.hoisted(() => ({
  UNSUPPORTED_SHIM: {
    supported: false,
    installed: false,
    path: null,
    target: null,
    linksToCurrent: false,
    linkedPath: null,
    linkedElsewhere: false,
    conflict: false,
    installTarget: null,
    installPath: null,
    needsElevation: false,
    currentExe: null,
    devBuild: false,
    entries: [],
  } as CliShimStatus,
}));

import SettingsView from "./SettingsView.svelte";

vi.mock("../ipc", () => ({
  updateSettings: vi.fn((s) => Promise.resolve(s)),
  exportBackup: vi.fn(() => Promise.resolve()),
  importBackup: vi.fn(() =>
    Promise.resolve({
      imported: 2,
      skipped: 0,
      replaced: true,
      agentsImported: 0,
      agentsSkipped: 0,
    }),
  ),
  checkUpdate: vi.fn(() =>
    Promise.resolve({
      available: false,
      version: null,
      notes: null,
      skipped: false,
    }),
  ),
  installUpdate: vi.fn(() => Promise.resolve()),
  skipUpdate: vi.fn(() => Promise.resolve()),
  // Default: unsupported (Windows) so the CLI group stays out of every other
  // suite; the CLI tests set an explicit status per case.
  cliShimStatus: vi.fn(() => Promise.resolve(UNSUPPORTED_SHIM)),
  installCliShim: vi.fn(() => Promise.resolve(UNSUPPORTED_SHIM)),
  uninstallCliShim: vi.fn(() => Promise.resolve(UNSUPPORTED_SHIM)),
  saveVariable: vi.fn(),
  deleteVariable: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(() => Promise.resolve("/backups/tp.json")),
  save: vi.fn(() => Promise.resolve("/backups/tp.json")),
}));
vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({
  writeText: vi.fn(() => Promise.resolve()),
}));

import {
  importBackup,
  checkUpdate,
  installUpdate,
  skipUpdate,
  updateSettings,
  cliShimStatus,
  installCliShim,
  uninstallCliShim,
} from "../ipc";

const SETTINGS: AppSettings = {
  launchAtLogin: false,
  showNotifications: true,
  themeMode: "system",
  autoReconnect: true,
  autoReconnectDelaySec: 3,
  autoReconnectMaxRetries: 5,
  showInDock: true,
  autoCheckUpdates: true,
  lastSkippedVersion: null,
  autoInstallCli: true,
  oledMode: false,
  railAutoHide: true,
  railAutoHideSec: 30,
};

describe("SettingsView — backup import mode", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    settings.set(SETTINGS);
    importMode.set("merge");
    toasts.set([]);
  });

  it("selecting Replace updates the import-mode store", async () => {
    render(SettingsView);
    const group = screen.getByRole("radiogroup", { name: /import mode/i });
    const replace = within(group).getByRole("radio", { name: "Replace" });
    await fireEvent.click(replace);
    expect(get(importMode)).toBe("replace");
    expect(replace).toHaveAttribute("aria-checked", "true");
  });

  it("imports the picked file using the selected mode", async () => {
    importMode.set("replace");
    render(SettingsView);
    await fireEvent.click(
      screen.getByRole("button", { name: /import configuration/i }),
    );
    // Confirm dialog appears after the file picker resolves.
    const confirm = await screen.findByRole("button", {
      name: /replace & import/i,
    });
    await fireEvent.click(confirm);
    expect(importBackup).toHaveBeenCalledWith("/backups/tp.json", "replace");
    await vi.waitFor(() => {
      const list = get(toasts);
      expect(list[list.length - 1]?.message).toBe("Imported 2 tunnels");
    });
  });

  it("reports imported and skipped agents in the import toast", async () => {
    vi.mocked(importBackup).mockResolvedValueOnce({
      imported: 1,
      skipped: 1,
      replaced: false,
      agentsImported: 2,
      agentsSkipped: 1,
    });
    render(SettingsView);
    await fireEvent.click(
      screen.getByRole("button", { name: /import configuration/i }),
    );
    await fireEvent.click(
      await screen.findByRole("button", { name: /^import$/i }),
    );
    expect(importBackup).toHaveBeenCalledWith("/backups/tp.json", "merge");
    await vi.waitFor(() => {
      const list = get(toasts);
      expect(list[list.length - 1]?.message).toBe(
        "Imported 1 tunnel, 2 agents, skipped 1 tunnel and 1 agent",
      );
    });
  });
});

describe("SettingsView — auto-hide left menu (Appearance)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    settings.set(SETTINGS);
    importMode.set("merge");
    themeMock.effectiveTheme.set("dark");
  });

  it("toggling auto-hide patches railAutoHide", async () => {
    render(SettingsView);
    const toggle = screen.getByRole("switch", {
      name: /auto-hide left menu/i,
    });
    expect(toggle).not.toBeDisabled();
    await fireEvent.click(toggle);
    expect(updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({ railAutoHide: false }),
    );
  });

  it("shows the wait input enabled and open when auto-hide is on", () => {
    render(SettingsView);
    const input = screen.getByLabelText(/auto-hide wait in seconds/i);
    expect(input).not.toBeDisabled();
    expect(input).toHaveValue(30);
    expect(input.closest(".sub-options")).toHaveClass("open");
  });

  it("disables the wait input when auto-hide is off", () => {
    settings.set({ ...SETTINGS, railAutoHide: false });
    render(SettingsView);
    const input = screen.getByLabelText(/auto-hide wait in seconds/i);
    expect(input).toBeDisabled();
    expect(input.closest(".sub-options")).not.toHaveClass("open");
  });

  it("commits a changed wait time", async () => {
    render(SettingsView);
    const input = screen.getByLabelText(/auto-hide wait in seconds/i);
    await fireEvent.input(input, { target: { value: "45" } });
    await fireEvent.change(input);
    expect(updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({ railAutoHideSec: 45 }),
    );
  });

  it("clamps a wait below 1 second to 1", async () => {
    render(SettingsView);
    const input = screen.getByLabelText(/auto-hide wait in seconds/i);
    await fireEvent.input(input, { target: { value: "0" } });
    await fireEvent.change(input);
    expect(updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({ railAutoHideSec: 1 }),
    );
    expect(input).toHaveValue(1);
  });

  it("clamps a wait above 3600 seconds to 3600", async () => {
    render(SettingsView);
    const input = screen.getByLabelText(/auto-hide wait in seconds/i);
    await fireEvent.input(input, { target: { value: "99999" } });
    await fireEvent.change(input);
    expect(updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({ railAutoHideSec: 3600 }),
    );
    expect(input).toHaveValue(3600);
  });
});

describe("SettingsView — OLED black toggle (Appearance)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    settings.set(SETTINGS);
    importMode.set("merge");
    themeMock.effectiveTheme.set("dark");
  });

  it("toggling OLED dispatches an updateSettings patch with oledMode", async () => {
    render(SettingsView);
    const toggle = screen.getByRole("switch", { name: /oled black/i });
    expect(toggle).not.toBeDisabled();
    await fireEvent.click(toggle);
    expect(updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({ oledMode: true }),
    );
  });

  it("is disabled in light mode (no effect when not dark)", () => {
    themeMock.effectiveTheme.set("light");
    render(SettingsView);
    expect(screen.getByRole("switch", { name: /oled black/i })).toBeDisabled();
  });
});

const AVAILABLE: UpdateStatus = {
  available: true,
  version: "2.1.0",
  notes: "Fixes and improvements",
  skipped: false,
};

describe("SettingsView — update banner (spec §8)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    settings.set(SETTINGS);
    importMode.set("merge");
    updateStatus.set(null);
    updateProgress.set(null);
    activeView.set("settings");
  });

  it("stays hidden (idle) when there is no update", () => {
    render(SettingsView);
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.queryByText(/available/i)).not.toBeInTheDocument();
  });

  it("renders the available state with version + notes disclosure", () => {
    updateStatus.set(AVAILABLE);
    render(SettingsView);
    expect(screen.getByText(/version 2\.1\.0 available/i)).toBeInTheDocument();
    // Notes are behind a disclosure, not dumped inline.
    expect(screen.getByText("Fixes and improvements")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /install & restart/i }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /skip this version/i }),
    ).toBeInTheDocument();
  });

  it("hides the banner when the available version is already skipped", () => {
    // Backend only persists lastSkippedVersion + emits settings://changed; the
    // banner must reconcile against the settings store, not wait for a new status.
    settings.set({ ...SETTINGS, lastSkippedVersion: "2.1.0" });
    updateStatus.set(AVAILABLE);
    render(SettingsView);
    expect(
      screen.queryByText(/version 2\.1\.0 available/i),
    ).not.toBeInTheDocument();
  });

  it("renders the error banner from a status.error event as a readable string", () => {
    // check_update now RETURNS Ok(status) with the failure in status.error and
    // emits it on update://status — the banner derives its error from the store.
    updateStatus.set({
      available: false,
      version: null,
      notes: null,
      skipped: false,
      error: "Could not reach the release server",
    });
    render(SettingsView);
    const alert = screen.getByRole("alert");
    expect(
      within(alert).getByText(/could not reach the release server/i),
    ).toBeInTheDocument();
    expect(alert.textContent).not.toContain("[object Object]");
  });

  it("stays idle when a status event carries no error", () => {
    updateStatus.set({
      available: false,
      version: null,
      notes: null,
      skipped: false,
      error: null,
    });
    render(SettingsView);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.queryByText(/update failed/i)).not.toBeInTheDocument();
  });

  it("'Install & restart' dispatches installUpdate()", async () => {
    updateStatus.set(AVAILABLE);
    render(SettingsView);
    await fireEvent.click(
      screen.getByRole("button", { name: /install & restart/i }),
    );
    expect(installUpdate).toHaveBeenCalledOnce();
  });

  it("'Skip this version' dispatches skipUpdate(version)", async () => {
    updateStatus.set(AVAILABLE);
    render(SettingsView);
    await fireEvent.click(
      screen.getByRole("button", { name: /skip this version/i }),
    );
    expect(skipUpdate).toHaveBeenCalledWith("2.1.0");
  });

  it("renders determinate download progress", () => {
    updateProgress.set([50, 100]);
    render(SettingsView);
    expect(screen.getByText(/downloading… 50%/i)).toBeInTheDocument();
    const bar = screen.getByRole("progressbar", {
      name: /update download progress/i,
    });
    expect(bar).toHaveAttribute("aria-valuenow", "50");
  });

  it("renders the indeterminate installing state", () => {
    updateProgress.set([0, null]);
    render(SettingsView);
    expect(screen.getByText(/installing…/i)).toBeInTheDocument();
  });

  it("renders the ready state when the download completes", () => {
    updateProgress.set([100, 100]);
    render(SettingsView);
    expect(screen.getByText(/update ready/i)).toBeInTheDocument();
  });

  it("shows a checking state while a check is in flight", async () => {
    let resolveCheck: (v: UpdateStatus) => void = () => {};
    vi.mocked(checkUpdate).mockReturnValueOnce(
      new Promise<UpdateStatus>((r) => {
        resolveCheck = r;
      }),
    );
    render(SettingsView);
    await fireEvent.click(screen.getByRole("button", { name: /check now/i }));
    expect(screen.getByText(/checking for updates…/i)).toBeInTheDocument();
    resolveCheck({
      available: false,
      version: null,
      notes: null,
      skipped: false,
    });
  });

  it("surfaces an install failure as the error state with a retry", async () => {
    vi.mocked(installUpdate).mockRejectedValueOnce("verify failed");
    updateStatus.set(AVAILABLE);
    render(SettingsView);
    await fireEvent.click(
      screen.getByRole("button", { name: /install & restart/i }),
    );
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText(/update failed/i)).toBeInTheDocument();
    expect(within(alert).getByText(/verify failed/i)).toBeInTheDocument();

    // Retry re-runs the check.
    await fireEvent.click(
      within(alert).getByRole("button", { name: /retry/i }),
    );
    expect(checkUpdate).toHaveBeenCalledOnce();
  });

  it("renders a structured {message} error as a readable string, never [object Object]", async () => {
    // The IPC layer rejects with a serialized Rust AppError (an object), which
    // used to string-coerce to "[object Object]". It must render its message.
    vi.mocked(installUpdate).mockRejectedValueOnce({
      message: "Signature verification failed",
      kind: "Update",
    });
    updateStatus.set(AVAILABLE);
    render(SettingsView);
    await fireEvent.click(
      screen.getByRole("button", { name: /install & restart/i }),
    );
    const alert = await screen.findByRole("alert");
    expect(
      within(alert).getByText(/signature verification failed/i),
    ).toBeInTheDocument();
    expect(alert.textContent).not.toContain("[object Object]");
  });

  it("never shows [object Object] for an opaque object error", async () => {
    // Object with no `message` — must fall back to JSON, not "[object Object]".
    vi.mocked(installUpdate).mockRejectedValueOnce({ code: 500 });
    updateStatus.set(AVAILABLE);
    render(SettingsView);
    await fireEvent.click(
      screen.getByRole("button", { name: /install & restart/i }),
    );
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).not.toContain("[object Object]");
    expect(within(alert).getByText(/500/)).toBeInTheDocument();
  });

  it("stays idle (no failure banner) when the error carries no message", async () => {
    // A benign/empty rejection (e.g. a silent startup check with no release)
    // must NOT raise a scary red "Update failed" banner.
    vi.mocked(checkUpdate).mockRejectedValueOnce({});
    render(SettingsView);
    await fireEvent.click(screen.getByRole("button", { name: /check now/i }));
    // Let the rejected promise settle.
    await Promise.resolve();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.queryByText(/update failed/i)).not.toBeInTheDocument();
  });

  it("error 'View log' switches to the activity view", async () => {
    vi.mocked(installUpdate).mockRejectedValueOnce("nope");
    updateStatus.set(AVAILABLE);
    render(SettingsView);
    await fireEvent.click(
      screen.getByRole("button", { name: /install & restart/i }),
    );
    const alert = await screen.findByRole("alert");
    await fireEvent.click(
      within(alert).getByRole("button", { name: /view log/i }),
    );
    expect(get(activeView)).toBe("activity");
  });
});

// --- Command line (CLI shim on PATH) ---

function shim(over: Partial<CliShimStatus> = {}): CliShimStatus {
  return { ...UNSUPPORTED_SHIM, supported: true, ...over };
}

const HEALTHY = shim({
  installed: true,
  path: "/Users/dev/.local/bin/tunnel-pilot",
  target: "userLocal",
  linksToCurrent: true,
  linkedPath: "/Applications/Tunnel Pilot.app/Contents/MacOS/tunnel-pilot",
  installTarget: "userLocal",
  installPath: "/Users/dev/.local/bin/tunnel-pilot",
});

const INSTALLABLE = shim({
  installTarget: "userLocal",
  installPath: "/Users/dev/.local/bin/tunnel-pilot",
});

describe("SettingsView — command line (CLI shim)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    settings.set(SETTINGS);
    updateStatus.set(null);
    updateProgress.set(null);
  });

  it("renders nothing on a platform without shim support", async () => {
    vi.mocked(cliShimStatus).mockResolvedValueOnce(UNSUPPORTED_SHIM);
    render(SettingsView);
    // Let the on-mount status resolve before asserting the absence.
    await screen.findByText(/backup & restore/i);
    expect(screen.queryByText(/command line/i)).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /^install$/i }),
    ).not.toBeInTheDocument();
  });

  it("shows the installed path and an example command, with Remove", async () => {
    vi.mocked(cliShimStatus).mockResolvedValueOnce(HEALTHY);
    render(SettingsView);
    expect(
      await screen.findByText("/Users/dev/.local/bin/tunnel-pilot"),
    ).toBeInTheDocument();
    expect(screen.getByText("tunnel-pilot list")).toBeInTheDocument();
    // The check glyph is decorative — the state must read as words too.
    expect(screen.getByText(/installed at/i)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /remove/i })).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /install$/i }),
    ).not.toBeInTheDocument();
  });

  it("install calls the ipc wrapper and re-renders from the response", async () => {
    vi.mocked(cliShimStatus).mockResolvedValueOnce(INSTALLABLE);
    vi.mocked(installCliShim).mockResolvedValueOnce(HEALTHY);
    render(SettingsView);
    const install = await screen.findByRole("button", { name: /^install$/i });
    await fireEvent.click(install);
    expect(installCliShim).toHaveBeenCalledOnce();
    // The row reflects the returned status, not an optimistic guess.
    expect(
      await screen.findByText("/Users/dev/.local/bin/tunnel-pilot"),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /remove/i })).toBeInTheDocument();
  });

  it("remove calls uninstall and falls back to the install affordance", async () => {
    vi.mocked(cliShimStatus).mockResolvedValueOnce(HEALTHY);
    vi.mocked(uninstallCliShim).mockResolvedValueOnce(INSTALLABLE);
    render(SettingsView);
    await fireEvent.click(
      await screen.findByRole("button", { name: /remove/i }),
    );
    expect(uninstallCliShim).toHaveBeenCalledOnce();
    expect(
      await screen.findByRole("button", { name: /^install$/i }),
    ).toBeInTheDocument();
  });

  it("warns about the password prompt only when elevation is needed", async () => {
    vi.mocked(cliShimStatus).mockResolvedValueOnce(INSTALLABLE);
    const plain = render(SettingsView);
    await screen.findByRole("button", { name: /^install$/i });
    expect(screen.queryByText(/administrator rights/i)).not.toBeInTheDocument();
    plain.unmount();

    vi.mocked(cliShimStatus).mockResolvedValueOnce(
      shim({
        installTarget: "usrLocal",
        installPath: "/usr/local/bin/tunnel-pilot",
        needsElevation: true,
      }),
    );
    render(SettingsView);
    // The ellipsis is the macOS "this opens a prompt" convention…
    const elevated = await screen.findByRole("button", { name: /install…/i });
    // …and the row says so in words, before anything is clicked.
    expect(
      screen.getByText(/needs administrator rights.*asked for your password/i),
    ).toBeInTheDocument();
    expect(elevated).toHaveAttribute(
      "title",
      expect.stringMatching(/administrator password/i),
    );
  });

  it("offers Repair when the shim points at another copy", async () => {
    vi.mocked(cliShimStatus).mockResolvedValueOnce(
      shim({
        installed: true,
        path: "/usr/local/bin/tunnel-pilot",
        target: "usrLocal",
        linkedElsewhere: true,
        linkedPath: "/Volumes/old/Tunnel Pilot.app/Contents/MacOS/tunnel-pilot",
        installTarget: "usrLocal",
        installPath: "/usr/local/bin/tunnel-pilot",
      }),
    );
    vi.mocked(installCliShim).mockResolvedValueOnce(HEALTHY);
    render(SettingsView);
    const repair = await screen.findByRole("button", { name: /^repair$/i });
    expect(
      screen.getByText(/points at a different copy of the app/i),
    ).toBeInTheDocument();
    await fireEvent.click(repair);
    expect(installCliShim).toHaveBeenCalledOnce();
  });

  it("explains a file conflict and offers no install button", async () => {
    vi.mocked(cliShimStatus).mockResolvedValueOnce(
      shim({
        installed: true,
        conflict: true,
        path: "/usr/local/bin/tunnel-pilot",
        target: "usrLocal",
      }),
    );
    render(SettingsView);
    expect(
      await screen.findByText(/another file already uses this name/i),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /install|repair|remove/i }),
    ).not.toBeInTheDocument();
  });

  it("disables the button on a dev build and says why", async () => {
    vi.mocked(cliShimStatus).mockResolvedValueOnce(
      shim({
        devBuild: true,
        installTarget: "userLocal",
        installPath: "/Users/dev/.local/bin/tunnel-pilot",
      }),
    );
    render(SettingsView);
    const install = await screen.findByRole("button", { name: /^install$/i });
    expect(install).toBeDisabled();
    expect(screen.getByText(/development build/i)).toBeInTheDocument();
  });

  it("toggling auto-install patches autoInstallCli", async () => {
    vi.mocked(cliShimStatus).mockResolvedValueOnce(INSTALLABLE);
    render(SettingsView);
    const toggle = await screen.findByRole("switch", {
      name: /install the terminal command automatically/i,
    });
    await fireEvent.click(toggle);
    expect(updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({ autoInstallCli: false }),
    );
  });

  it("treats a cancelled password prompt as benign and re-reads the status", async () => {
    vi.mocked(cliShimStatus)
      .mockResolvedValueOnce(
        shim({
          installTarget: "usrLocal",
          installPath: "/usr/local/bin/tunnel-pilot",
          needsElevation: true,
        }),
      )
      .mockResolvedValueOnce(
        shim({
          installTarget: "usrLocal",
          installPath: "/usr/local/bin/tunnel-pilot",
          needsElevation: true,
        }),
      );
    vi.mocked(installCliShim).mockRejectedValueOnce({
      kind: "invalidInput",
      message: "administrator authorization was cancelled",
    });
    render(SettingsView);
    await fireEvent.click(
      await screen.findByRole("button", { name: /install…/i }),
    );
    expect(cliShimStatus).toHaveBeenCalledTimes(2);
    // Still offering the install; no scary failure copy in the row.
    expect(
      await screen.findByRole("button", { name: /install…/i }),
    ).toBeInTheDocument();
  });
});

describe("SettingsView — variables", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    settings.set(SETTINGS);
    variables.set([
      {
        name: "DB_USER",
        secret: false,
        value: "kalfian",
        hasStoredValue: false,
        allowedEndpoints: [],
      },
    ]);
  });

  it("renders the Variables section with its list", () => {
    render(SettingsView);
    expect(
      screen.getByRole("heading", { name: "Variables" }),
    ).toBeInTheDocument();
    expect(screen.getByText("{{DB_USER}}")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /add variable/i }),
    ).toBeInTheDocument();
  });
});
