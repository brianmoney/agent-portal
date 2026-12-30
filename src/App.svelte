<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { fade } from "svelte/transition";
  import type { AgentConfig, TunnelGroup } from "./lib/types";
  import { connectedCount } from "./lib/stores/forwards";
  import { keychainUnavailable, settings } from "./lib/stores/settings";
  import {
    agents,
    requestAddAgent,
    requestEditAgent,
  } from "./lib/stores/agents";
  import { groups } from "./lib/stores/groups";
  import {
    assignAgentGroup,
    reorderAgents,
    reorderGroups,
    updateGroup,
  } from "./lib/ipc";
  import {
    agentMonogram,
    groupAgentSections,
    moveIdTo,
    orderedGroupIds,
    swapIds,
  } from "./lib/agentGroups";
  import { groupColorVar } from "./lib/ui/groupColors";
  import { pushToast } from "./lib/ui/toast";
  import {
    activeAgentId,
    agentActivity,
    agentLaunchState,
    agentLinkBarOpen,
    readyAgents,
    agentDot,
    refreshAgentActivity,
    requestOpenAgent,
    switchToLoadedAgent,
    toggleAgentLinkBar,
    reloadActiveCanvas,
    openActiveInBrowser,
    closeActiveCanvas,
    showAgentList,
  } from "./lib/agentWorkspace";
  import { activeView, type ViewId } from "./lib/ui/view";
  import { isMacOS, isWindows } from "./lib/ui/platform";
  import { isWeb } from "./lib/runtime";
  import { isInsecureRemote } from "./lib/platform";
  import { appWindowTitle, setWindowTitle } from "./lib/ui/windowTitle";
  import {
    closeWindow,
    minimizeWindow,
    toggleMaximizeWindow,
    trackMaximized,
  } from "./lib/ui/windowControls";
  import { paletteOpen, togglePalette } from "./lib/stores/palette";
  import { requestAddForm } from "./lib/stores/commands";
  import SidebarItem from "./lib/components/ui/SidebarItem.svelte";
  import Icon from "./lib/components/ui/Icon.svelte";
  import ToastHost from "./lib/components/ui/ToastHost.svelte";
  import CommandPalette from "./lib/components/CommandPalette.svelte";
  import InsecureHttpNotice from "./lib/components/InsecureHttpNotice.svelte";
  import AgentsView from "./lib/routes/AgentsView.svelte";
  import ConnectionsView from "./lib/routes/ConnectionsView.svelte";
  import LogsView from "./lib/routes/LogsView.svelte";
  import SettingsView from "./lib/routes/SettingsView.svelte";

  // The custom titlebar is window chrome: Tauri windows on macOS and Windows
  // have one. A browser (web mode) keeps its own; Linux keeps native OS
  // decorations.
  const mac = !isWeb && isMacOS();
  const win = !isWeb && isWindows();
  const customTitlebar = mac || win;
  const insecure = isInsecureRemote();

  // The active agent's name is part of the window title (and, on the custom
  // titlebar, shown in the middle of the bar). No active agent = app only.
  const activeAgentName = $derived.by(() => {
    const id = $activeAgentId;
    return id ? ($agents.find((agent) => agent.id === id)?.name ?? null) : null;
  });
  $effect(() => {
    setWindowTitle(appWindowTitle(activeAgentName));
  });

  // Maximized state drives the Windows titlebar's Maximize/Restore icon.
  let windowMaximized = $state(false);
  let stopMaximized: (() => void) | null = null;
  let titlebarDisposed = false;

  // Compact rail (icon-only) on narrow windows (spec §3 Compact < 640).
  let compact = $state(false);
  let reducedMotion = $state(false);

  // User-collapsed rail: auto-hide to just the four destination icons.
  // Clicking any of them expands the menu again; the chevron toggle at the
  // rail foot collapses/expands explicitly. Persisted (same pattern as the
  // former internal agent-rail preference).
  const NAV_COLLAPSED_KEY = "agent-portal.navCollapsed";
  function readNavCollapsed(): boolean {
    try {
      return window.localStorage.getItem(NAV_COLLAPSED_KEY) === "true";
    } catch {
      return false;
    }
  }
  let navCollapsed = $state(readNavCollapsed());
  $effect(() => {
    try {
      window.localStorage.setItem(NAV_COLLAPSED_KEY, String(navCollapsed));
    } catch {
      // Storage unavailable (private mode, web sandbox) — preference is best-effort.
    }
  });

  /** Effective icon-only mode: narrow window OR user-collapsed. */
  const iconOnly = $derived(compact || navCollapsed);

  function expandNav(): void {
    navCollapsed = false;
  }

  function toggleNav(): void {
    navCollapsed = !navCollapsed;
  }

  // Idle auto-collapse setting (Settings → Appearance): when on, after the
  // configured wait with no key presses (or clicks/taps/scrolls) the rail
  // folds to icons-only; when off it never auto-collapses. The wait defaults
  // to 30s and is clamped to 1..=3600 whole seconds so a hand-edited config
  // cannot cause an instant loop or an overflowed timeout.
  const railAutoHide = $derived($settings?.railAutoHide ?? true);
  const railAutoHideSec = $derived($settings?.railAutoHideSec ?? 30);
  const navIdleMs = $derived(
    Math.min(3600, Math.max(1, Math.trunc(railAutoHideSec))) * 1000,
  );
  let navIdleTimer: ReturnType<typeof setTimeout> | null = null;

  function clearNavIdleTimer(): void {
    if (navIdleTimer !== null) {
      clearTimeout(navIdleTimer);
      navIdleTimer = null;
    }
  }

  function armNavIdleTimer(): void {
    clearNavIdleTimer();
    if (navCollapsed || !railAutoHide) return;
    const delayMs = navIdleMs;
    navIdleTimer = setTimeout(() => {
      navIdleTimer = null;
      navCollapsed = true;
    }, delayMs);
  }

  function noteNavActivity(): void {
    armNavIdleTimer();
  }

  $effect(() => {
    // Runs on mount and whenever navCollapsed or the auto-hide setting flips:
    // expanding (manually or by clicking an icon) re-arms the countdown,
    // collapsing disarms it, toggling off cancels it, and changing the wait
    // re-arms with the new delay.
    void navCollapsed;
    void railAutoHide;
    void railAutoHideSec;
    armNavIdleTimer();
    const events: (keyof WindowEventMap)[] = [
      "keydown",
      "pointerdown",
      "wheel",
      "touchstart",
      "scroll",
    ];
    const opts: AddEventListenerOptions = { passive: true };
    for (const name of events) {
      window.addEventListener(name, noteNavActivity, opts);
    }
    return () => {
      for (const name of events) {
        window.removeEventListener(name, noteNavActivity, opts);
      }
      clearNavIdleTimer();
    };
  });
  $effect(() => {
    const narrow = window.matchMedia("(max-width: 640px)");
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    const sync = (): void => {
      compact = narrow.matches;
      reducedMotion = motion.matches;
    };
    sync();
    narrow.addEventListener("change", sync);
    motion.addEventListener("change", sync);
    return () => {
      narrow.removeEventListener("change", sync);
      motion.removeEventListener("change", sync);
    };
  });

  // Secondary destinations live at the bottom of the rail; agents live at the
  // top under the Agents heading.
  const BOTTOM_NAV: {
    id: ViewId;
    icon: "plug" | "activity" | "settings";
    label: string;
  }[] = [
    { id: "connections", icon: "plug", label: "Connections" },
    { id: "activity", icon: "activity", label: "Activity" },
    { id: "settings", icon: "settings", label: "Settings" },
  ];

  function openAgentFromRail(agent: AgentConfig): void {
    if ($activeView !== "agents") {
      activeView.set("agents");
      requestOpenAgent(agent.id);
      return;
    }
    // Already on Agents: an already-loaded canvas is only shown (no
    // prepare_agent re-probe / tunnel toggle). `pendingAgentOpen` is
    // consumed by AgentsView's effect after a tick; going through
    // `switchToLoadedAgent` here keeps the loaded fast-path in one call.
    void switchToLoadedAgent(agent);
  }

  function addAgentFromRail(): void {
    if ($activeView !== "agents") activeView.set("agents");
    requestAddAgent();
  }

  function editAgentFromRail(agent: AgentConfig): void {
    if ($activeView !== "agents") activeView.set("agents");
    requestEditAgent(agent.id);
  }

  function selectAgentsFromRail(): void {
    if ($activeView !== "agents") {
      activeView.set("agents");
      return;
    }
    // Already on Agents with a canvas open: go back to the configured agent
    // list (with its + button). Loaded canvases stay cached in the background.
    if ($activeAgentId) showAgentList();
  }

  function toggleAgentGroup(group: TunnelGroup): void {
    void updateGroup(group.id, {
      name: group.name,
      color: group.color,
      collapsed: !group.collapsed,
    }).catch(() => {});
  }

  // Agents share their tunnel groups with connections. In the rail they are
  // listed under their group, and each group expands/collapses (persisted).
  const agentSections = $derived(groupAgentSections($agents, $groups));
  type RailRow =
    | { kind: "group"; group: TunnelGroup }
    | { kind: "agent"; agent: AgentConfig };
  const railRows = $derived.by<RailRow[]>(() => {
    if (iconOnly) {
      return agentSections.flatMap((section) =>
        section.agents.map((agent) => ({ kind: "agent" as const, agent })),
      );
    }
    const rows: RailRow[] = [];
    for (const section of agentSections) {
      if (section.group) rows.push({ kind: "group", group: section.group });
      if (!section.group || !section.group.collapsed) {
        for (const agent of section.agents) {
          rows.push({ kind: "agent", agent });
        }
      }
    }
    return rows;
  });

  // Only shown while dragging a grouped agent: Ungrouped has no header row,
  // and may have no rows at all when every agent belongs to a group, so this
  // is the explicit way to drag one out. Hidden at rest so it does not read as
  // an empty group; it sits below the scrollable list, so it never reflows it.
  const showUngroupedDropZone = $derived.by(() => {
    if (iconOnly || draggingKind !== "agent" || draggingId === null) {
      return false;
    }
    const dragged = $agents.find((a) => a.id === draggingId);
    return dragged !== undefined && effectiveGroupId(dragged) !== null;
  });

  // --- Rail drag & drop + keyboard reorder --------------------------------
  // Agents and groups are reordered through IPC; the stores are read-through
  // mirrors, so nothing is mutated optimistically. The backend emits the new
  // order and the rail re-renders from it. Drag state is container-local:
  // `draggingKind`/`draggingId` identify the source; `dropTarget` holds the
  // row currently hovered plus how a reorder should land relative to it.
  type RailDragKind = "agent" | "group";
  type RailDropMode = "reorder" | "assign";
  type RailDropPosition = "before" | "after";
  interface RailDropTarget {
    key: string;
    mode: RailDropMode;
    position: RailDropPosition;
  }
  let draggingKind = $state<RailDragKind | null>(null);
  let draggingId = $state<string | null>(null);
  let dropTarget = $state<RailDropTarget | null>(null);
  let announce = $state("");

  const UNGROUPED_TARGET_KEY = "ungrouped";

  function agentTargetKey(id: string): string {
    return `agent:${id}`;
  }
  function groupTargetKey(id: string): string {
    return `group:${id}`;
  }

  function isDropTargetKey(key: string): boolean {
    return dropTarget !== null && dropTarget.key === key;
  }

  /** True for the accent insertion line rendered on a reorder target row. */
  function isReorderInsertion(
    key: string,
    position: RailDropPosition,
  ): boolean {
    return (
      dropTarget !== null &&
      dropTarget.key === key &&
      dropTarget.mode === "reorder" &&
      dropTarget.position === position
    );
  }

  /** Fallback "before" when the pointer position was never recorded. */
  function dropPositionFor(key: string, mode: RailDropMode): RailDropPosition {
    return dropTarget !== null &&
      dropTarget.key === key &&
      dropTarget.mode === mode
      ? dropTarget.position
      : "before";
  }

  /**
   * Top half of the hovered row inserts before it, bottom half inserts after.
   * Geometry-less synthetic events (or a detached row) fall back to "before".
   */
  function pointerDropPosition(e: DragEvent): RailDropPosition {
    let rect: DOMRect | null = null;
    if (e.currentTarget instanceof HTMLElement) {
      rect = e.currentTarget.getBoundingClientRect();
    }
    if (rect === null || rect.height <= 0) {
      let row: Element | null = null;
      if (e.target instanceof Element) {
        row = e.target.closest(".agent-row, .group-row");
      }
      if (row === null && e.currentTarget instanceof Element) {
        row = e.currentTarget.querySelector(".agent-row, .group-row");
      }
      if (row instanceof HTMLElement) rect = row.getBoundingClientRect();
    }
    if (rect === null || rect.height <= 0) return "before";
    return e.clientY < rect.top + rect.height / 2 ? "before" : "after";
  }

  /**
   * Effective group of an agent in the rail — unknown/stale groupIds render
   * under Ungrouped, matching `groupAgentSections`.
   */
  function effectiveGroupId(agent: AgentConfig): string | null {
    if (!agent.groupId) return null;
    return $groups.some((g) => g.id === agent.groupId) ? agent.groupId : null;
  }

  function groupLabel(groupId: string | null): string {
    if (groupId === null) return "Ungrouped";
    return $groups.find((g) => g.id === groupId)?.name ?? "Ungrouped";
  }

  function clearRailDrag(): void {
    draggingKind = null;
    draggingId = null;
    dropTarget = null;
  }

  // Drag gestures are disabled in the compact/collapsed (icon-only) rail.
  function onAgentDragStart(e: DragEvent, agent: AgentConfig): void {
    if (iconOnly) {
      e.preventDefault();
      return;
    }
    e.stopPropagation();
    draggingKind = "agent";
    draggingId = agent.id;
    dropTarget = null;
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = "move";
      e.dataTransfer.setData("text/plain", agent.id);
    }
  }

  function onGroupDragStart(e: DragEvent, group: TunnelGroup): void {
    if (iconOnly) {
      e.preventDefault();
      return;
    }
    e.stopPropagation();
    draggingKind = "group";
    draggingId = group.id;
    dropTarget = null;
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = "move";
      e.dataTransfer.setData("text/plain", group.id);
    }
  }

  function onAgentDragOver(e: DragEvent, agent: AgentConfig): void {
    if (iconOnly || draggingKind === null || draggingId === null) return;
    if (draggingKind !== "agent" || agent.id === draggingId) {
      dropTarget = null;
      return;
    }
    const dragged = $agents.find((a) => a.id === draggingId);
    if (!dragged) {
      dropTarget = null;
      return;
    }
    // Same effective group → reorder with top/bottom-half placement; another
    // group → reassign to the target row's effective group (null = Ungrouped).
    const reorder = effectiveGroupId(dragged) === effectiveGroupId(agent);
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    dropTarget = {
      key: agentTargetKey(agent.id),
      mode: reorder ? "reorder" : "assign",
      position: reorder ? pointerDropPosition(e) : "before",
    };
  }

  function onGroupDragOver(e: DragEvent, group: TunnelGroup): void {
    if (iconOnly || draggingKind === null || draggingId === null) return;
    if (draggingKind === "group") {
      if (group.id === draggingId) {
        dropTarget = null;
        return;
      }
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
      dropTarget = {
        key: groupTargetKey(group.id),
        mode: "reorder",
        position: pointerDropPosition(e),
      };
      return;
    }
    const dragged = $agents.find((a) => a.id === draggingId);
    // An agent dropped on its own group header is a no-op; only a different
    // effective group is a valid reassignment target.
    if (!dragged || effectiveGroupId(dragged) === group.id) {
      dropTarget = null;
      return;
    }
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    dropTarget = {
      key: groupTargetKey(group.id),
      mode: "assign",
      position: "before",
    };
  }

  function onAgentDrop(e: DragEvent, targetAgent: AgentConfig): void {
    if (
      iconOnly ||
      draggingKind !== "agent" ||
      draggingId === null ||
      draggingId === targetAgent.id
    ) {
      clearRailDrag();
      return;
    }
    e.preventDefault();
    const draggedId = draggingId;
    const dragged = $agents.find((a) => a.id === draggedId);
    const position = dropPositionFor(agentTargetKey(targetAgent.id), "reorder");
    clearRailDrag();
    if (!dragged) return;
    const fromGroup = effectiveGroupId(dragged);
    const toGroup = effectiveGroupId(targetAgent);
    if (fromGroup === toGroup) {
      // Same group → reorder relative to the hovered row's top/bottom half.
      const allIds = $agents.map((a) => a.id);
      const next = moveIdTo(allIds, draggedId, targetAgent.id, position);
      announce = `${dragged.name} moved ${position} ${targetAgent.name} in ${groupLabel(toGroup)}`;
      void reorderAgents(next).catch((err) =>
        pushToast(`Reorder failed: ${String(err)}`, { tone: "error" }),
      );
      return;
    }
    // Different group → reassign; the backend picks the order within it.
    announce = `${dragged.name} moved to ${groupLabel(toGroup)}`;
    void assignAgentGroup(draggedId, toGroup).catch((err) =>
      pushToast(`Move to group failed: ${String(err)}`, { tone: "error" }),
    );
  }

  function onGroupDrop(e: DragEvent, targetGroup: TunnelGroup): void {
    if (iconOnly || draggingKind === null || draggingId === null) {
      clearRailDrag();
      return;
    }
    const kind = draggingKind;
    const draggedId = draggingId;
    if (kind === "group") {
      if (draggedId === targetGroup.id) {
        clearRailDrag();
        return;
      }
      e.preventDefault();
      const position = dropPositionFor(
        groupTargetKey(targetGroup.id),
        "reorder",
      );
      clearRailDrag();
      const next = moveIdTo(
        orderedGroupIds($groups),
        draggedId,
        targetGroup.id,
        position,
      );
      const draggedGroup = $groups.find((g) => g.id === draggedId);
      announce = `${draggedGroup?.name ?? "Group"} moved ${position} ${targetGroup.name}`;
      void reorderGroups(next).catch((err) =>
        pushToast(`Reorder failed: ${String(err)}`, { tone: "error" }),
      );
      return;
    }
    const dragged = $agents.find((a) => a.id === draggedId);
    if (!dragged || effectiveGroupId(dragged) === targetGroup.id) {
      clearRailDrag();
      return;
    }
    e.preventDefault();
    clearRailDrag();
    announce = `${dragged.name} moved to ${targetGroup.name}`;
    void assignAgentGroup(draggedId, targetGroup.id).catch((err) =>
      pushToast(`Move to group failed: ${String(err)}`, { tone: "error" }),
    );
  }

  // Dedicated Ungrouped drop zone — Ungrouped has no group header row, so
  // this is the way to drag an agent out when no Ungrouped agent row exists
  // to drop onto, and it makes the Ungrouped target explicit either way.
  function onUngroupedDragOver(e: DragEvent): void {
    if (iconOnly || draggingKind !== "agent" || draggingId === null) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    dropTarget = {
      key: UNGROUPED_TARGET_KEY,
      mode: "assign",
      position: "before",
    };
  }

  function onUngroupedDrop(e: DragEvent): void {
    if (iconOnly || draggingKind !== "agent" || draggingId === null) {
      clearRailDrag();
      return;
    }
    e.preventDefault();
    const draggedId = draggingId;
    const dragged = $agents.find((a) => a.id === draggedId);
    clearRailDrag();
    if (!dragged) return;
    announce = `${dragged.name} moved to Ungrouped`;
    void assignAgentGroup(draggedId, null).catch((err) =>
      pushToast(`Move to group failed: ${String(err)}`, { tone: "error" }),
    );
  }

  /** Clear the hover highlight when the pointer leaves a row / the list. */
  function onRowDragLeave(e: DragEvent, key: string): void {
    const next = e.relatedTarget;
    const current = e.currentTarget;
    if (
      next instanceof Node &&
      current instanceof Node &&
      current.contains(next)
    ) {
      return;
    }
    if (dropTarget !== null && dropTarget.key === key) dropTarget = null;
  }

  // Alt+Arrow swaps an agent with its adjacent sibling in the same effective
  // group (computed over the FULL agent order, then persisted).
  function onAgentRowKeydown(e: KeyboardEvent, agent: AgentConfig): void {
    if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    const dir = e.key === "ArrowUp" ? -1 : 1;
    const allIds = $agents.map((a) => a.id);
    const byId = new Map($agents.map((a) => [a.id, a] as const));
    const groupId = effectiveGroupId(agent);
    const siblings = allIds.filter((id) => {
      const candidate = byId.get(id);
      return candidate !== undefined && effectiveGroupId(candidate) === groupId;
    });
    const index = siblings.indexOf(agent.id);
    const nextIndex = index + dir;
    if (index === -1 || nextIndex < 0 || nextIndex >= siblings.length) return;
    const targetId = siblings[nextIndex];
    if (targetId === undefined) return;
    announce = `${agent.name} moved to position ${nextIndex + 1} of ${siblings.length} in ${groupLabel(groupId)}`;
    void reorderAgents(swapIds(allIds, agent.id, targetId)).catch((err) =>
      pushToast(`Reorder failed: ${String(err)}`, { tone: "error" }),
    );
  }

  // Alt+Arrow swaps a group with its adjacent group in display order.
  function onGroupRowKeydown(e: KeyboardEvent, group: TunnelGroup): void {
    if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    const dir = e.key === "ArrowUp" ? -1 : 1;
    const groupIds = orderedGroupIds($groups);
    const index = groupIds.indexOf(group.id);
    const nextIndex = index + dir;
    if (index === -1 || nextIndex < 0 || nextIndex >= groupIds.length) return;
    const targetId = groupIds[nextIndex];
    if (targetId === undefined) return;
    announce = `${group.name} moved to position ${nextIndex + 1} of ${groupIds.length}`;
    void reorderGroups(swapIds(groupIds, group.id, targetId)).catch((err) =>
      pushToast(`Reorder failed: ${String(err)}`, { tone: "error" }),
    );
  }

  let activityTimer: ReturnType<typeof setInterval> | null = null;
  onMount(() => {
    // Boot pre-warm runs from `main.ts` after the first hydrate lands (the
    // agents store is empty here); see `prewarmReadyAgents`.
    void refreshAgentActivity();
    activityTimer = setInterval(() => void refreshAgentActivity(), 5000);
    if (win) {
      void trackMaximized((max) => {
        windowMaximized = max;
      }).then((stop) => {
        if (titlebarDisposed) stop();
        else stopMaximized = stop;
      });
    }
  });
  onDestroy(() => {
    titlebarDisposed = true;
    stopMaximized?.();
    stopMaximized = null;
    if (activityTimer !== null) clearInterval(activityTimer);
  });

  function onKeydown(e: KeyboardEvent): void {
    if (!(e.metaKey || e.ctrlKey)) return;
    // ⌘K / Ctrl+K toggles the palette from anywhere (even over a dialog).
    if (e.key === "k") {
      e.preventDefault();
      togglePalette();
      return;
    }
    // While the palette owns focus, let it handle its own keys (it manages
    // ⌘N/⌘,/nav internally via its action list).
    if ($paletteOpen) return;
    if (e.key === "n") {
      e.preventDefault();
      requestAddForm();
    } else if (e.key === "1") {
      e.preventDefault();
      activeView.set("agents");
    } else if (e.key === "2") {
      e.preventDefault();
      activeView.set("connections");
    } else if (e.key === "3") {
      e.preventDefault();
      activeView.set("activity");
    } else if (e.key === "4" || e.key === ",") {
      e.preventDefault();
      activeView.set("settings");
    }
  }

  const fadeMs = $derived(reducedMotion ? 0 : 150);
</script>

<svelte:window onkeydown={onKeydown} />

<div class="app" class:mac>
  {#if customTitlebar}
    <!-- macOS: custom transparent titlebar = drag region; native traffic lights
         sit at the left, so pad the title clear of them (spec §3).
         Windows: custom frameless titlebar (native decorations removed in Rust
         setup) with app name left, active agent name centered and our own
         window controls right. -->
    <div class="titlebar" class:win data-tauri-drag-region>
      <span class="app-name" data-tauri-drag-region>Agent Portal</span>
      {#if activeAgentName}
        <span class="active-agent-title" data-tauri-drag-region
          >{activeAgentName}</span
        >
      {/if}
      {#if win}
        <!-- Interactive controls opt out of the drag region; real <button>s are
             clickable to Tauri's drag handler on their own too. -->
        <div class="window-controls" data-tauri-drag-region="false">
          <button
            type="button"
            class="win-btn"
            aria-label="Minimize"
            title="Minimize"
            onclick={() => minimizeWindow()}
          >
            <Icon name="minus" size={13} />
          </button>
          <button
            type="button"
            class="win-btn"
            aria-label={windowMaximized ? "Restore" : "Maximize"}
            title={windowMaximized ? "Restore" : "Maximize"}
            onclick={() => toggleMaximizeWindow()}
          >
            <Icon name={windowMaximized ? "restore" : "maximize"} size={13} />
          </button>
          <button
            type="button"
            class="win-btn close"
            aria-label="Close"
            title="Close"
            onclick={() => closeWindow()}
          >
            <Icon name="x" size={13} />
          </button>
        </div>
      {/if}
    </div>
  {/if}

  <div class="main">
    <nav
      class="rail"
      class:compact={iconOnly}
      class:collapsed={navCollapsed}
      aria-label="Primary"
    >
      <section class="agents-section" aria-label="Agents">
        <div class="agents-head" class:compact={iconOnly}>
          <button
            type="button"
            class="agents-title"
            class:active={$activeView === "agents"}
            class:compact={iconOnly}
            aria-label="Agents"
            title={navCollapsed ? "Agents — click to expand menu" : "Agents"}
            onclick={() => {
              selectAgentsFromRail();
              expandNav();
            }}
          >
            <Icon name="monitor" size={15} />
            {#if !iconOnly}
              <span class="agents-label">Agents</span>
            {/if}
          </button>
          <button
            type="button"
            class="rail-icon-btn"
            aria-label="Add agent"
            title="Add agent"
            onclick={addAgentFromRail}
          >
            <Icon name="plus" size={15} />
          </button>
        </div>

        <ul class="agent-list" class:compact={iconOnly} aria-label="Agents">
          {#each railRows as row (row.kind === "group" ? `g:${row.group.id}` : `a:${row.agent.id}`)}
            {#if row.kind === "group"}
              {@const group = row.group}
              {@const groupKey = groupTargetKey(group.id)}
              <li
                class="group-item"
                class:dragging={draggingKind === "group" &&
                  draggingId === group.id}
                class:drop-target={isDropTargetKey(groupKey)}
                class:drop-before={isReorderInsertion(groupKey, "before")}
                class:drop-after={isReorderInsertion(groupKey, "after")}
                draggable={!iconOnly}
                ondragstart={(e) => onGroupDragStart(e, group)}
                ondragover={(e) => onGroupDragOver(e, group)}
                ondrop={(e) => onGroupDrop(e, group)}
                ondragend={clearRailDrag}
                ondragleave={(e) => onRowDragLeave(e, groupKey)}
              >
                <button
                  type="button"
                  class="group-row"
                  aria-expanded={!group.collapsed}
                  aria-label={`${group.name} group`}
                  aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
                  title={group.collapsed
                    ? `Expand ${group.name}`
                    : `Collapse ${group.name}`}
                  onclick={() => toggleAgentGroup(group)}
                  onkeydown={(e) => onGroupRowKeydown(e, group)}
                >
                  <span
                    class="group-chev"
                    class:collapsed={group.collapsed}
                    aria-hidden="true"
                  >
                    <Icon name="chevron-down" size={12} />
                  </span>
                  <span
                    class="group-swatch"
                    style="background: {groupColorVar(group.color)}"
                    aria-hidden="true"
                  ></span>
                  <span class="group-name">{group.name}</span>
                </button>
              </li>
            {:else}
              {@const agent = row.agent}
              {@const agentKey = agentTargetKey(agent.id)}
              {@const info = agentDot(
                agent.id,
                $agentLaunchState,
                $agentActivity,
                $readyAgents,
              )}
              {@const current = $activeAgentId === agent.id}
              {@const groupColor = agent.groupId
                ? groupColorVar(
                    $groups.find((g) => g.id === agent.groupId)?.color ?? null,
                  )
                : null}
              <li
                class="agent-item"
                class:compact={iconOnly}
                class:dragging={draggingKind === "agent" &&
                  draggingId === agent.id}
                class:drop-target={isDropTargetKey(agentKey)}
                class:drop-before={isReorderInsertion(agentKey, "before")}
                class:drop-after={isReorderInsertion(agentKey, "after")}
                draggable={!iconOnly}
                ondragstart={(e) => onAgentDragStart(e, agent)}
                ondragover={(e) => onAgentDragOver(e, agent)}
                ondrop={(e) => onAgentDrop(e, agent)}
                ondragend={clearRailDrag}
                ondragleave={(e) => onRowDragLeave(e, agentKey)}
              >
                <button
                  type="button"
                  class="agent-row"
                  class:active={current}
                  class:compact={iconOnly}
                  aria-current={current ? "page" : undefined}
                  aria-label={`${agent.name}: ${info.label}`}
                  aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
                  title={`${agent.name} — ${info.label}`}
                  onkeydown={(e) => onAgentRowKeydown(e, agent)}
                  onclick={() => {
                    openAgentFromRail(agent);
                    expandNav();
                  }}
                >
                  {#if iconOnly}
                    <span
                      class="agent-tile"
                      style="--tile-edge: {groupColor ?? 'transparent'}"
                      aria-hidden="true"
                    >
                      <span class="agent-tile-mono">{agentMonogram(agent)}</span
                      >
                      <span
                        class={`agent-tile-badge ${info.tone}`}
                        class:pulse={info.pulse}
                      ></span>
                    </span>
                  {:else}
                    <span
                      class={`dot ${info.tone}`}
                      class:pulse={info.pulse}
                      aria-hidden="true"
                    ></span>
                    <span class="agent-name">{agent.name}</span>
                  {/if}
                </button>
                {#if !iconOnly}
                  <button
                    type="button"
                    class="agent-edit"
                    aria-label={`Edit ${agent.name} configuration`}
                    title={`Edit ${agent.name}…`}
                    onclick={() => editAgentFromRail(agent)}
                  >
                    <Icon name="more-horizontal" size={14} />
                  </button>
                {/if}
              </li>
            {/if}
          {/each}
          {#if $agents.length === 0 && !iconOnly}
            <li class="agent-empty">No agents yet</li>
          {/if}
        </ul>

        {#if showUngroupedDropZone}
          <div
            class="ungrouped-row"
            class:drop-target={isDropTargetKey(UNGROUPED_TARGET_KEY)}
            role="group"
            aria-label="Move to Ungrouped"
            ondragover={onUngroupedDragOver}
            ondrop={onUngroupedDrop}
            ondragleave={(e) => onRowDragLeave(e, UNGROUPED_TARGET_KEY)}
          >
            <span class="ungrouped-label">Ungrouped</span>
          </div>
        {/if}

        <div class="sr-only" role="status" aria-live="polite">
          {announce}
        </div>

        {#if $activeAgentId}
          <div class="canvas-tools" class:compact={iconOnly}>
            <button
              type="button"
              class="tool-btn"
              aria-label="Reload agent page"
              title="Reload agent page"
              onclick={() => void reloadActiveCanvas()}
            >
              <Icon name="refresh-cw" size={14} />
            </button>
            <button
              type="button"
              class="tool-btn"
              aria-label="Open agent in browser"
              title="Open agent in browser"
              onclick={() => void openActiveInBrowser()}
            >
              <Icon name="play" size={14} />
            </button>
            <button
              type="button"
              class="tool-btn"
              class:on={$agentLinkBarOpen}
              aria-pressed={$agentLinkBarOpen}
              aria-label="Paste pairing link"
              title="Paste pairing / sign-in link"
              onclick={toggleAgentLinkBar}
            >
              <Icon name="key-round" size={14} />
            </button>
            <button
              type="button"
              class="tool-btn"
              aria-label="Close canvas"
              title="Close canvas"
              onclick={() => void closeActiveCanvas()}
            >
              <Icon name="x" size={14} />
            </button>
          </div>
        {/if}
      </section>

      <div class="rail-bottom">
        <div class="rail-items">
          {#each BOTTOM_NAV as item (item.id)}
            <SidebarItem
              icon={item.icon}
              label={item.label}
              active={$activeView === item.id}
              badge={item.id === "connections" ? $connectedCount : undefined}
              compact={iconOnly}
              onclick={() => {
                activeView.set(item.id);
                expandNav();
              }}
            />
          {/each}
        </div>

        <!-- Persistent ⌘K affordance (spec §2: always visible in the rail). -->
        <button
          type="button"
          class="palette-cue"
          class:compact={iconOnly}
          aria-label="Open command palette"
          title="Command palette (⌘K)"
          onclick={togglePalette}
        >
          <Icon name="search" size={15} />
          {#if !iconOnly}
            <span class="cue-label">Search</span>
            <span class="cue-kbd mono">⌘K</span>
          {/if}
        </button>

        <button
          type="button"
          class="nav-toggle"
          class:compact={iconOnly}
          aria-expanded={!navCollapsed}
          aria-label={navCollapsed ? "Expand menu" : "Collapse menu"}
          title={navCollapsed ? "Expand menu" : "Collapse menu"}
          onclick={toggleNav}
        >
          <span class="nav-toggle-chev" class:collapsed={navCollapsed}>
            <Icon name="chevron-down" size={14} />
          </span>
          {#if !iconOnly}
            <span class="nav-toggle-label">Collapse menu</span>
          {/if}
        </button>
      </div>
    </nav>

    <main class="content">
      {#if insecure}
        <InsecureHttpNotice layout="strip" />
      {/if}
      {#if $keychainUnavailable}
        <div class="keychain-warn" role="alert">
          <Icon name="alert-triangle" size={15} />
          <span>
            {#if isWeb}
              No keychain on the server — SSH passwords are stored there in a
              plaintext fallback file.
            {:else}
              OS keychain unavailable — SSH passwords are stored in a local
              plaintext fallback file.
            {/if}
          </span>
        </div>
      {/if}

      <div class="view-host">
        {#key $activeView}
          <div class="view-wrap" in:fade={{ duration: fadeMs }}>
            {#if $activeView === "agents"}
              <AgentsView />
            {:else if $activeView === "connections"}
              <ConnectionsView />
            {:else if $activeView === "activity"}
              <LogsView />
            {:else}
              <SettingsView />
            {/if}
          </div>
        {/key}
      </div>
    </main>
  </div>

  {#if $paletteOpen}
    <CommandPalette />
  {/if}

  <ToastHost />
</div>

<style>
  .app {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--bg);
    color: var(--text);
  }
  .titlebar {
    position: relative;
    flex: none;
    height: var(--titlebar-h);
    display: flex;
    align-items: center;
    /* clear the native traffic lights on the left (spec §3 ~76px) */
    padding-left: 76px;
    border-bottom: var(--border-w) solid var(--divider);
  }
  /* Windows has no traffic lights; app name sits near the left edge. */
  .titlebar.win {
    padding-left: var(--sp-4);
  }
  .app-name {
    font-size: var(--fs-body-sm);
    font-weight: 600;
    color: var(--text-2);
    pointer-events: none;
  }
  /* Centered active-agent label; kept clear of the left app name and traffic
     lights. Truncates on narrow windows. */
  .active-agent-title {
    position: absolute;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    max-width: calc(100% - 320px);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-body-sm);
    font-weight: 600;
    color: var(--text);
    pointer-events: none;
  }

  .window-controls {
    margin-left: auto;
    align-self: stretch;
    display: flex;
  }
  .win-btn {
    width: 46px;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--text-2);
    cursor: default;
  }
  .win-btn:hover {
    background: var(--hover);
    color: var(--text);
  }
  .win-btn:active {
    background: var(--active);
  }
  .win-btn:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: -2px;
  }
  .win-btn.close:hover {
    background: #e81123;
    color: #ffffff;
  }
  .win-btn.close:active {
    background: #f1707a;
    color: #ffffff;
  }

  .main {
    flex: 1;
    display: grid;
    grid-template-columns: 184px 1fr;
    min-height: 0;
  }
  .main:has(.rail.compact) {
    grid-template-columns: 52px 1fr;
  }
  /* Width animates via the grid track; respect reduced motion. */
  @media (prefers-reduced-motion: no-preference) {
    .main {
      transition: grid-template-columns var(--dur-reorder) var(--ease-standard);
    }
  }

  .rail {
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    padding: var(--sp-3) var(--sp-2) var(--sp-2);
    border-right: var(--border-w) solid var(--divider);
    background: var(--bg);
    overflow: hidden;
  }
  .rail.compact {
    padding: var(--sp-3) var(--sp-2) var(--sp-2);
    align-items: center;
  }
  .agents-section {
    flex: 1;
    min-height: 0;
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
  }
  .rail.compact .agents-section {
    align-items: center;
  }
  .agents-head {
    flex: none;
    width: 100%;
    display: flex;
    align-items: center;
    gap: var(--sp-1);
  }
  .agents-head.compact {
    flex-direction: column;
    justify-content: center;
    gap: var(--sp-2);
  }
  .agents-title {
    flex: 1;
    min-width: 0;
    height: 30px;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: 0 var(--sp-2);
    border: 0;
    border-radius: var(--radius-xs);
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
  }
  .agents-title:hover {
    background: var(--hover);
    color: var(--text);
  }
  .agents-title.active {
    background: var(--active);
    color: var(--text);
  }
  .agents-title.compact {
    flex: none;
    width: 32px;
    height: 32px;
    justify-content: center;
    padding: 0;
  }
  .agents-label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-body-sm);
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }
  .rail-icon-btn {
    flex: none;
    width: 30px;
    height: 30px;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: var(--radius-xs);
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
  }
  .rail-icon-btn:hover {
    background: var(--hover);
    color: var(--text);
  }
  .rail-icon-btn:focus-visible,
  .agents-title:focus-visible,
  .agent-row:focus-visible,
  .agent-edit:focus-visible,
  .group-row:focus-visible,
  .tool-btn:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: 1px;
  }
  .agent-list {
    box-sizing: border-box;
    list-style: none;
    flex: 1;
    min-height: 0;
    width: 100%;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
    scrollbar-width: thin;
  }
  .agent-list.compact {
    align-items: center;
  }
  .group-item {
    width: 100%;
    min-width: 0;
  }
  .group-row {
    box-sizing: border-box;
    width: 100%;
    height: 24px;
    display: flex;
    align-items: center;
    gap: var(--sp-1);
    padding: 0 var(--sp-2);
    border: 0;
    border-radius: var(--radius-xs);
    background: transparent;
    color: var(--text-3);
    cursor: pointer;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.03em;
    text-transform: uppercase;
  }
  .group-row:hover {
    background: var(--hover);
    color: var(--text-2);
  }
  .group-chev {
    flex: none;
    display: grid;
    place-items: center;
    transition: transform var(--dur-fast) var(--ease-standard);
  }
  .group-chev.collapsed {
    transform: rotate(-90deg);
  }
  .group-swatch {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 2px;
  }
  .group-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-align: left;
  }
  .agent-item {
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 2px;
    width: 100%;
    min-width: 0;
  }
  .agent-item.compact {
    width: auto;
    justify-content: center;
  }
  .agent-row {
    box-sizing: border-box;
    flex: 1;
    min-width: 0;
    height: 34px;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: 0 var(--sp-2);
    border: var(--border-w) solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
    text-align: left;
    min-width: 0;
  }
  .agent-row:hover {
    background: var(--hover);
    color: var(--text);
  }
  .agent-row.active {
    background: var(--active);
    border-color: var(--border);
    color: var(--text);
  }
  .agent-row.compact {
    flex: none;
    width: 34px;
    height: 34px;
    justify-content: center;
    padding: 0;
  }
  /* Rail DnD states: source fades, valid target gets the accent ring + tint. */
  .group-item.dragging,
  .agent-item.dragging {
    opacity: 0.6;
  }
  .group-item[draggable="true"] .group-row,
  .agent-item[draggable="true"] .agent-row {
    cursor: grab;
  }
  .group-item.dragging .group-row,
  .agent-item.dragging .agent-row {
    cursor: grabbing;
  }
  .group-item.drop-target .group-row,
  .agent-item.drop-target .agent-row {
    background: var(--accent-subtle);
    outline: var(--border-w-emph) solid var(--accent);
    outline-offset: -1px;
  }
  /* Reorder insertion line: 2px accent edge drawn with an inset shadow so
     nothing reflows. Top half of the row = before, bottom half = after. */
  .group-item.drop-before .group-row,
  .agent-item.drop-before .agent-row {
    outline: none;
    box-shadow: inset 0 2px 0 0 var(--accent);
  }
  .group-item.drop-after .group-row,
  .agent-item.drop-after .agent-row {
    outline: none;
    box-shadow: inset 0 -2px 0 0 var(--accent);
  }
  /* Explicit Ungrouped target: dim dashed label that lights up on hover. */
  .ungrouped-row {
    flex: none;
    box-sizing: border-box;
    width: 100%;
    min-height: 24px;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0 var(--sp-2);
    border: 1px dashed var(--border);
    border-radius: var(--radius-xs);
    color: var(--text-3);
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.03em;
    text-transform: uppercase;
    user-select: none;
  }
  .ungrouped-row.drop-target {
    background: var(--accent-subtle);
    border-color: var(--accent);
    color: var(--text-2);
    outline: var(--border-w-emph) solid var(--accent);
    outline-offset: -1px;
  }
  .agent-edit {
    flex: none;
    width: 26px;
    height: 30px;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: var(--radius-xs);
    background: transparent;
    color: var(--text-3);
    cursor: pointer;
    opacity: 0.7;
  }
  .agent-item:hover .agent-edit,
  .agent-edit:hover,
  .agent-edit:focus-visible {
    background: var(--hover);
    color: var(--text);
    opacity: 1;
  }
  .agent-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-body-sm);
  }
  .agent-empty {
    padding: var(--sp-2) var(--sp-1);
    font-size: var(--fs-body-sm);
    color: var(--text-3);
    text-align: center;
  }
  .dot {
    flex: none;
    width: 9px;
    height: 9px;
    border-radius: var(--radius-full);
    background: var(--status-idle);
  }
  .dot.green {
    background: var(--status-connected);
  }
  .dot.yellow {
    background: var(--status-pending);
  }
  .dot.red {
    background: var(--status-error);
  }
  .dot.gray {
    background: var(--status-idle);
  }
  .dot.pulse {
    animation: rail-dot-pulse 1.2s ease-in-out infinite;
  }
  @keyframes rail-dot-pulse {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.3;
    }
  }
  /* Collapsed-rail identity tile: monogram centre, group-colour left edge,
     status badge on the corner. 32px fits the 52px rail with padding. */
  .agent-tile {
    position: relative;
    flex: none;
    width: 32px;
    height: 32px;
    display: grid;
    place-items: center;
    border-radius: var(--radius-sm);
    border: var(--border-w) solid var(--border);
    background: var(--surface-2);
    box-shadow: inset 3px 0 0 0 var(--tile-edge, transparent);
  }
  .agent-row:hover .agent-tile {
    border-color: var(--border-strong);
  }
  .agent-tile-mono {
    font-size: var(--fs-mono-sm);
    font-weight: 700;
    letter-spacing: 0.02em;
    color: var(--text);
    line-height: 1;
  }
  .agent-tile-badge {
    position: absolute;
    top: -3px;
    right: -3px;
    width: 10px;
    height: 10px;
    border-radius: var(--radius-full);
    border: 2px solid var(--bg);
    background: var(--status-idle);
  }
  .agent-tile-badge.green {
    background: var(--status-connected);
  }
  .agent-tile-badge.yellow {
    background: var(--status-pending);
  }
  .agent-tile-badge.red {
    background: var(--status-error);
  }
  .agent-tile-badge.gray {
    background: var(--status-idle);
  }
  .agent-tile-badge.pulse {
    animation: rail-dot-pulse 1.2s ease-in-out infinite;
  }
  .canvas-tools {
    flex: none;
    width: 100%;
    display: flex;
    flex-wrap: wrap;
    gap: 2px;
    padding-top: var(--sp-2);
    border-top: var(--border-w) solid var(--divider);
  }
  .canvas-tools.compact {
    flex-direction: column;
    align-items: center;
  }
  .tool-btn {
    width: 32px;
    height: 30px;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: var(--radius-xs);
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
  }
  .tool-btn:hover {
    background: var(--hover);
    color: var(--text);
  }
  .tool-btn.on {
    background: var(--active);
    color: var(--accent-text);
  }
  .rail-bottom {
    flex: none;
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    padding-top: var(--sp-2);
    border-top: var(--border-w) solid var(--divider);
  }
  .rail.compact .rail-bottom {
    align-items: center;
  }
  .rail.collapsed {
    align-items: center;
  }
  .rail.collapsed .agents-section {
    align-items: center;
  }
  .rail.collapsed .agents-head {
    flex-direction: column;
    justify-content: center;
    gap: var(--sp-2);
  }
  .rail.collapsed .agent-list {
    align-items: center;
  }
  .rail.collapsed .canvas-tools {
    flex-direction: column;
    align-items: center;
  }
  .rail.collapsed .rail-bottom {
    align-items: center;
  }
  .rail.collapsed .rail-items {
    align-items: center;
  }
  .nav-toggle {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--sp-2);
    width: 100%;
    height: 30px;
    padding: 0 var(--sp-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-3);
    cursor: pointer;
  }
  .nav-toggle:hover {
    background: var(--hover);
    color: var(--text);
  }
  .nav-toggle:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: 1px;
  }
  .nav-toggle.compact {
    width: 32px;
    height: 32px;
    padding: 0;
  }
  .nav-toggle-chev {
    display: grid;
    place-items: center;
    /* chevron-down rotated to point left (= collapse); 180° = right (= expand) */
    transform: rotate(90deg);
    transition: transform var(--dur-fast) var(--ease-standard);
  }
  .nav-toggle-chev.collapsed {
    transform: rotate(270deg);
  }
  .nav-toggle-label {
    font-size: var(--fs-body-sm);
    font-weight: 500;
  }
  .rail-items {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    width: 100%;
  }
  .rail.compact .rail-items {
    align-items: center;
  }

  .palette-cue {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    width: 100%;
    padding: var(--sp-2) var(--sp-3);
    border: var(--border-w) solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--text-2);
    cursor: pointer;
    transition:
      background-color var(--dur-fast) var(--ease-standard),
      border-color var(--dur-fast) var(--ease-standard);
  }
  .palette-cue.compact {
    width: var(--hit-min);
    height: var(--hit-min);
    justify-content: center;
    padding: 0;
  }
  .palette-cue:hover {
    background: var(--hover);
    border-color: var(--border-strong);
    color: var(--text);
  }
  .palette-cue:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: 2px;
  }
  .cue-label {
    flex: 1;
    text-align: left;
    font-size: var(--fs-body-sm);
  }
  .cue-kbd {
    flex: none;
    font-size: var(--fs-mono-sm);
    color: var(--text-3);
  }

  .content {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    /* Establish a container so screens reflow to the CONTENT-area width
       (excludes the rail), per spec §3 breakpoints. */
    container: content / inline-size;
  }
  .keychain-warn {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: var(--sp-2) var(--sp-6);
    background: var(--status-pending-bg);
    color: var(--status-pending-fg);
    font-size: var(--fs-body-sm);
    border-bottom: var(--border-w) solid var(--divider);
  }
  .view-host {
    position: relative;
    flex: 1;
    min-height: 0;
  }
  .view-wrap {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    margin: -1px;
    overflow: hidden;
    clip: rect(0, 0, 0, 0);
    white-space: nowrap;
    border: 0;
  }
</style>
