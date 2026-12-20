<script lang="ts">
  /**
   * Agents view (PLAN.md §4): a compact agent rail for one-click switching
   * (with a passive activity dot), the launcher cards, and the native canvas —
   * which fills the whole stage. The old header/subtitle and permanent URL bar
   * are gone; the pairing-link bar appears only when needed and hides again
   * once the agent is loaded. Agent pages are never iframed; pairing links are
   * used once in memory and never saved.
   */
  import { onDestroy, onMount } from "svelte";
  import type {
    AgentActivityView,
    AgentConfig,
    AgentInput,
    AgentKind,
    ForwardStatus,
  } from "../types";
  import { agents, agentDraft } from "../stores/agents";
  import { forwards } from "../stores/forwards";
  import { splitAgentUrl } from "../agentUrl";
  import { canvasHost } from "../canvas";
  import { isWeb } from "../runtime";
  import {
    deleteAgent,
    getAgentActivity,
    openAgentUrl,
    prepareAgent,
  } from "../ipc";
  import { pushToast } from "../ui/toast";
  import Button from "../components/ui/Button.svelte";
  import Icon from "../components/ui/Icon.svelte";
  import ConfirmDialog from "../components/ConfirmDialog.svelte";
  import AgentFormDialog from "../components/AgentFormDialog.svelte";

  type LaunchState =
    | { phase: "preparing" }
    | {
        phase: "ready" | "needsSignIn";
        url: string;
        tunnelStatus: ForwardStatus | null;
        httpStatus: number | null;
      }
    | { phase: "unreachable"; error: string };

  type DotTone = "green" | "yellow" | "red" | "gray";
  interface DotInfo {
    tone: DotTone;
    label: string;
    pulse: boolean;
  }

  const KIND_LABEL: Record<AgentKind, string> = {
    dsh: "DSH",
    opencode: "OpenCode",
    web: "Web",
  };
  const RAIL_KEY = "agent-portal.agentRailCollapsed";
  const READY_KEY = "agent-portal.readyAgents";

  let form = $state<{
    mode: "add" | "edit";
    agent?: AgentConfig;
    draft?: AgentInput | null;
  } | null>(null);
  let confirmTarget = $state<AgentConfig | null>(null);
  let deleting = $state(false);
  let launchState = $state<Record<string, LaunchState>>({});
  let activity = $state<Record<string, AgentActivityView>>({});
  /** Non-secret marker: agents whose canvas has loaded successfully before.
   * Suppresses the "may need sign-in" yellow dot for a cookie-authenticated
   * DSH/OpenCode session that the cookie-less backend probe sees as 401. */
  let readyAgents = $state<Record<string, boolean>>({});
  /** Agents that currently have a live (shown or hidden) canvas webview. */
  let loadedIds = $state<Record<string, boolean>>({});

  let railCollapsed = $state(false);
  let open = $state(false);
  let activeId = $state<string | null>(null);
  let canvasUrl = $state("");
  let canvasError = $state("");
  let launchingId = $state<string | null>(null);
  let linkBarOpen = $state(false);

  let stage = $state<HTMLDivElement | null>(null);
  let observer: ResizeObserver | null = null;
  let activityTimer: ReturnType<typeof setInterval> | null = null;
  let mounted = false;

  const activeState = $derived(activeId ? launchState[activeId] : undefined);

  // A Connections row's "Create agent…" opens the New agent dialog here.
  $effect(() => {
    const draft = $agentDraft;
    if (draft) {
      form = { mode: "add", draft };
      agentDraft.set(null);
    }
  });

  function measure() {
    if (!stage) return null;
    const r = stage.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return null;
    return { x: r.left, y: r.top, width: r.width, height: r.height };
  }

  async function syncBounds(): Promise<void> {
    if (!open || !canvasHost || !activeId) return;
    const id = activeId;
    const b = measure();
    if (!b) return;
    try {
      await canvasHost.setBounds(id, b);
    } catch {
      // Canvas may be mid-close while the window is being torn down.
    }
  }

  function readReadyAgents(): Record<string, boolean> {
    try {
      const raw = localStorage.getItem(READY_KEY);
      if (!raw) return {};
      const parsed: unknown = JSON.parse(raw);
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
        return {};
      }
      const out: Record<string, boolean> = {};
      for (const [id, value] of Object.entries(parsed)) {
        if (value === true) out[id] = true;
      }
      return out;
    } catch {
      return {};
    }
  }

  function persistReadyAgents(): void {
    try {
      localStorage.setItem(READY_KEY, JSON.stringify(readyAgents));
    } catch {
      // Storage is best-effort; the dot still clears for this session.
    }
  }

  function markReady(id: string): void {
    if (readyAgents[id]) return;
    readyAgents = { ...readyAgents, [id]: true };
    persistReadyAgents();
  }

  function clearReady(id: string): void {
    if (!readyAgents[id]) return;
    const next = { ...readyAgents };
    delete next[id];
    readyAgents = next;
    persistReadyAgents();
  }

  function message(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  function toggleRail(): void {
    railCollapsed = !railCollapsed;
    try {
      localStorage.setItem(RAIL_KEY, railCollapsed ? "1" : "0");
    } catch {
      // Storage is best-effort; the toggle still works for this session.
    }
    void syncBounds();
  }

  function forwardLabel(agent: AgentConfig): string {
    if (!agent.forwardId) return "Direct URL";
    const f = $forwards.find((x) => x.id === agent.forwardId);
    return f ? `via ${f.name}` : "forward missing";
  }

  // Activity dot (DSH-sidebar style): green = ready/reachable, yellow = the
  // portal needs your sign-in, red = unreachable/error, gray/pulsing = tunnel
  // down / connecting / not sampled yet.
  function dotFor(
    agentId: string,
    st: LaunchState | undefined,
    act: AgentActivityView | undefined,
    busy: boolean,
  ): DotInfo {
    if (busy || st?.phase === "preparing") {
      return { tone: "gray", label: "Starting…", pulse: true };
    }
    if (st?.phase === "needsSignIn") {
      return { tone: "yellow", label: "Needs sign-in", pulse: false };
    }
    if (st?.phase === "unreachable") {
      return { tone: "red", label: st.error, pulse: false };
    }
    if (st?.phase === "ready") {
      return { tone: "green", label: "Ready", pulse: false };
    }
    switch (act?.status) {
      case "ready":
        return { tone: "green", label: "Reachable", pulse: false };
      case "needsSignIn":
        // The cookie-less probe gets 401 from DSH/OpenCode even when the
        // webview session is signed in: yellow only until this agent has
        // loaded successfully once (the marker persists, no secret).
        return readyAgents[agentId]
          ? { tone: "green", label: "Reachable", pulse: false }
          : { tone: "yellow", label: "May need sign-in", pulse: false };
      case "unreachable":
        return {
          tone: "red",
          label: act.error ?? "Unreachable",
          pulse: false,
        };
      case "tunnelDown":
        return {
          tone: "gray",
          label: act.error ?? "Tunnel disconnected",
          pulse: false,
        };
      case "connecting":
        return {
          tone: "gray",
          label: act.error ?? "Tunnel connecting…",
          pulse: true,
        };
      default:
        return { tone: "gray", label: "Not checked yet", pulse: false };
    }
  }

  async function refreshActivity(): Promise<void> {
    if (isWeb) return;
    try {
      const rows = await getAgentActivity();
      if (!mounted) return;
      const next: Record<string, AgentActivityView> = {};
      for (const row of rows) next[row.agentId] = row;
      activity = next;
    } catch {
      // Keep the last sample; dots must never flicker on a transient failure.
    }
  }

  function markActiveReady(): void {
    if (!activeId) return;
    const existing = launchState[activeId];
    const tunnelStatus =
      existing &&
      existing.phase !== "preparing" &&
      existing.phase !== "unreachable"
        ? existing.tunnelStatus
        : null;
    const httpStatus =
      existing &&
      existing.phase !== "preparing" &&
      existing.phase !== "unreachable"
        ? existing.httpStatus
        : null;
    launchState = {
      ...launchState,
      [activeId]: {
        phase: "ready",
        url: canvasUrl.trim(),
        tunnelStatus,
        httpStatus,
      },
    };
    linkBarOpen = false;
    markReady(activeId);
  }

  /**
   * Show or create the agent's canvas. An already-loaded agent webview is
   * only shown + repositioned (no page reload); a pairing link is navigated
   * only when the webview already existed, otherwise it is the initial load.
   */
  async function openCanvasFor(
    id: string,
    openUrl: string,
    baseUrl: string,
    pairingUrl: string | null,
  ): Promise<boolean> {
    if (!canvasHost) {
      canvasError = "The canvas is only available in the desktop app.";
      return false;
    }
    const b = measure();
    if (!b) {
      canvasError = "The canvas pane has no size yet.";
      return false;
    }
    canvasError = "";
    const alreadyLoaded = loadedIds[id] === true;
    try {
      await canvasHost.open(id, openUrl, b);
      if (alreadyLoaded && pairingUrl) {
        // Re-pairing an already-loaded tab: the one explicit navigation.
        await canvasHost.navigate(id, pairingUrl);
      }
      loadedIds = { ...loadedIds, [id]: true };
      activeId = id;
      // Show the saved base URL in the bar; a one-time pairing link is
      // already loaded and must not be kept for a later Reload.
      canvasUrl = baseUrl;
      open = true;
      markReady(id);
      return true;
    } catch (e) {
      canvasError = message(e);
      return false;
    }
  }

  async function runAgent(
    agent: AgentConfig,
    target: "canvas" | "browser",
    pairingUrl: string | null = null,
  ): Promise<void> {
    if (launchingId !== null) return;
    launchingId = agent.id;
    canvasError = "";
    launchState = { ...launchState, [agent.id]: { phase: "preparing" } };
    try {
      const res = await prepareAgent(agent.id);
      if (res.agentStatus === "unreachable") {
        launchState = {
          ...launchState,
          [agent.id]: {
            phase: "unreachable",
            error: res.error ?? "The agent is unreachable.",
          },
        };
        return;
      }
      // A 401 from the cookie-less health probe does not mean this canvas
      // needs a pairing link: the webview may already hold a signed-in
      // session. Never auto-show the yellow hint/warning for it — the key
      // button toggles the pairing bar when needed.
      launchState = {
        ...launchState,
        [agent.id]: {
          phase: "ready",
          url: res.url,
          tunnelStatus: res.tunnelStatus,
          httpStatus: res.httpStatus,
        },
      };
      const openUrl = pairingUrl ?? res.url;
      if (target === "browser") {
        await openAgentUrl(openUrl);
        markReady(agent.id);
      } else {
        linkBarOpen = false;
        await openCanvasFor(agent.id, openUrl, res.url, pairingUrl);
      }
    } catch (e) {
      launchState = {
        ...launchState,
        [agent.id]: { phase: "unreachable", error: message(e) },
      };
    } finally {
      launchingId = null;
      void refreshActivity();
    }
  }

  async function selectAgent(agent: AgentConfig): Promise<void> {
    if (open && activeId === agent.id) return;
    await runAgent(agent, "canvas");
  }

  function onAgentSaved(agent: AgentConfig, pairingUrl: string | null): void {
    form = null;
    if (pairingUrl) {
      // "Add & open" / "Save & open": use the one-time pairing link now.
      void runAgent(agent, "canvas", pairingUrl);
    } else {
      void refreshActivity();
    }
  }

  async function reloadCanvas(): Promise<void> {
    if (!canvasHost || !open || !activeId) return;
    const id = activeId;
    canvasError = "";
    try {
      await canvasHost.navigate(id, canvasUrl.trim());
      // A pasted pairing link was loaded and disappeared into the agent's
      // session: replace it with the saved base URL for later reloads.
      const split = splitAgentUrl(canvasUrl);
      if (!split.invalid && split.base !== "") canvasUrl = split.base;
      // The page is working now; clear the hint and the yellow dot.
      markActiveReady();
    } catch (e) {
      canvasError = message(e);
    }
  }

  async function openCanvasInBrowser(): Promise<void> {
    canvasError = "";
    try {
      await openAgentUrl(canvasUrl.trim());
      const split = splitAgentUrl(canvasUrl);
      if (!split.invalid && split.base !== "") canvasUrl = split.base;
      markActiveReady();
    } catch (e) {
      canvasError = message(e);
    }
  }

  async function closeCanvas(): Promise<void> {
    if (!canvasHost) return;
    canvasError = "";
    linkBarOpen = false;
    const id = activeId;
    try {
      // Destroy the active agent's webview; keep the other loaded canvases
      // hidden-but-alive so switching back to them is instant.
      if (id) await canvasHost.close(id);
      await canvasHost.hideAll();
    } catch (e) {
      canvasError = message(e);
    } finally {
      if (id) {
        const next = { ...loadedIds };
        delete next[id];
        loadedIds = next;
      }
      open = false;
      activeId = null;
    }
  }

  async function confirmDelete(): Promise<void> {
    const target = confirmTarget;
    if (!target || deleting) return;
    deleting = true;
    try {
      if (canvasHost) {
        if (loadedIds[target.id]) {
          await canvasHost.close(target.id).catch(() => {});
        }
        if (activeId === target.id) {
          await canvasHost.hideAll().catch(() => {});
        }
      }
      if (activeId === target.id) {
        open = false;
        activeId = null;
        linkBarOpen = false;
      }
      if (loadedIds[target.id]) {
        const next = { ...loadedIds };
        delete next[target.id];
        loadedIds = next;
      }
      await deleteAgent(target.id);
      clearReady(target.id);
      const next = { ...launchState };
      delete next[target.id];
      launchState = next;
      pushToast("Agent deleted", { tone: "success" });
      confirmTarget = null;
      void refreshActivity();
    } catch (e) {
      pushToast(`Delete failed: ${message(e)}`, { tone: "error" });
    } finally {
      deleting = false;
    }
  }

  const onWindowResize = (): void => void syncBounds();

  onMount(() => {
    mounted = true;
    readyAgents = readReadyAgents();
    try {
      railCollapsed = localStorage.getItem(RAIL_KEY) === "1";
    } catch {
      // Storage is best-effort.
    }
    observer = new ResizeObserver(() => void syncBounds());
    if (stage) observer.observe(stage);
    window.addEventListener("resize", onWindowResize);
    void refreshActivity();
    activityTimer = setInterval(() => void refreshActivity(), 5000);
  });

  onDestroy(() => {
    mounted = false;
    if (activityTimer !== null) clearInterval(activityTimer);
    observer?.disconnect();
    window.removeEventListener("resize", onWindowResize);
    if (canvasHost) void canvasHost.closeAll().catch(() => {});
  });
</script>

<div class="agents">
  <aside class="rail" class:collapsed={railCollapsed} aria-label="Agents">
    <div class="rail-head">
      {#if !railCollapsed}
        <span class="rail-title">Agents</span>
      {/if}
      <button
        type="button"
        class="icon-btn"
        aria-label="Add agent"
        title="Add agent"
        onclick={() => (form = { mode: "add" })}
      >
        <Icon name="plus" size={16} />
      </button>
      <button
        type="button"
        class="icon-btn"
        aria-label={railCollapsed ? "Expand agent list" : "Collapse agent list"}
        title={railCollapsed
          ? "Expand agent list (maximize canvas)"
          : "Collapse agent list (maximize canvas)"}
        onclick={toggleRail}
      >
        <span class="collapse-icon"><Icon name="chevron-down" size={16} /></span
        >
      </button>
    </div>

    <ul class="agent-list">
      {#each $agents as agent (agent.id)}
        {@const busy = launchingId === agent.id}
        {@const info = dotFor(
          agent.id,
          launchState[agent.id],
          activity[agent.id],
          busy,
        )}
        {@const current = open && activeId === agent.id}
        <li>
          <button
            type="button"
            class="agent-row"
            class:active={current}
            disabled={launchingId !== null && !busy}
            aria-label={`${agent.name}: ${info.label}`}
            title={`${agent.name} — ${info.label}`}
            aria-current={current ? "page" : undefined}
            onclick={() => void selectAgent(agent)}
          >
            <span
              class={`dot ${info.tone}`}
              class:pulse={info.pulse}
              aria-hidden="true"
            ></span>
            {#if !railCollapsed}
              <span class="agent-name">{agent.name}</span>
              {#if current}
                <span class="current-mark" aria-hidden="true">
                  <Icon name="monitor" size={13} />
                </span>
              {/if}
            {/if}
          </button>
        </li>
      {/each}
    </ul>

    {#if open}
      <div class="rail-foot">
        <button
          type="button"
          class="icon-btn"
          aria-label="Reload agent page"
          title="Reload agent page"
          onclick={() => void reloadCanvas()}
        >
          <Icon name="refresh-cw" size={15} />
        </button>
        <button
          type="button"
          class="icon-btn"
          aria-label="Open agent in browser"
          title="Open agent in browser"
          onclick={() => void openCanvasInBrowser()}
        >
          <Icon name="play" size={15} />
        </button>
        <button
          type="button"
          class="icon-btn"
          class:on={linkBarOpen}
          aria-label="Paste pairing link"
          title="Paste pairing / sign-in link"
          aria-pressed={linkBarOpen}
          onclick={() => (linkBarOpen = !linkBarOpen)}
        >
          <Icon name="key-round" size={15} />
        </button>
        <button
          type="button"
          class="icon-btn"
          aria-label="Close canvas"
          title="Close canvas"
          onclick={() => void closeCanvas()}
        >
          <Icon name="x" size={15} />
        </button>
      </div>
    {/if}
  </aside>

  <div class="main">
    {#if open && linkBarOpen}
      <div
        class="linkbar"
        class:signin={activeState?.phase === "needsSignIn"}
        role="status"
      >
        <span class="link-hint">
          {#if activeState?.phase === "needsSignIn"}
            Sign-in needed — paste the pairing link and Load.
          {:else}
            Paste a pairing / sign-in link (never saved).
          {/if}
        </span>
        <div class="url-field">
          <Icon name="key-round" size={14} />
          <input
            class="url"
            bind:value={canvasUrl}
            aria-label="Pairing or sign-in link"
            placeholder="http://127.0.0.1:43080/?token=…"
            spellcheck="false"
            autocomplete="off"
            onkeydown={(e) => {
              if (e.key === "Enter") void reloadCanvas();
            }}
          />
        </div>
        <Button
          variant="secondary"
          size="sm"
          iconLeft="refresh-cw"
          onclick={() => void reloadCanvas()}
        >
          Load
        </Button>
      </div>
    {/if}

    {#if canvasError}
      <div class="error" role="alert">
        <Icon name="alert-triangle" size={14} />
        <span>{canvasError}</span>
      </div>
    {/if}
    {#if isWeb}
      <div class="error" role="alert">
        <Icon name="alert-triangle" size={14} />
        <span>The canvas is only available in the desktop app.</span>
      </div>
    {/if}

    <div class="stage" bind:this={stage}>
      {#if open}
        <div class="pane">
          <span class="pane-note">Agent canvas open</span>
        </div>
      {:else if $agents.length === 0}
        <div class="empty">
          <Icon name="monitor" size={28} />
          <p class="lead">No agents yet</p>
          <p class="hint">
            Add an agent for a local or tunneled web UI (DSH, OpenCode, or any
            HTTP agent). Paste its base URL or its pairing / sign-in link: only
            the loopback base is saved, and the link opens it once.
          </p>
          <Button
            variant="primary"
            iconLeft="plus"
            onclick={() => (form = { mode: "add" })}
          >
            Add your first agent
          </Button>
        </div>
      {:else}
        <div class="list">
          {#each $agents as agent (agent.id)}
            {@const st = launchState[agent.id]}
            {@const busy = launchingId === agent.id}
            <article class="card" data-agent-id={agent.id}>
              <header class="card-head">
                <h2 class="card-name">{agent.name}</h2>
                <span class="kind">{KIND_LABEL[agent.kind]}</span>
              </header>
              <dl class="meta">
                <div>
                  <dt>Tunnel</dt>
                  <dd>{forwardLabel(agent)}</dd>
                </div>
                <div>
                  <dt>URL</dt>
                  <dd class="mono">{agent.url}</dd>
                </div>
              </dl>

              {#if st}
                <div
                  class="state"
                  class:ok={st.phase === "ready"}
                  class:warn={st.phase === "needsSignIn"}
                  class:bad={st.phase === "unreachable"}
                  role="status"
                >
                  {#if st.phase === "preparing"}
                    <Icon name="clock" size={14} />
                    <span>Connecting tunnel and checking the agent…</span>
                  {:else if st.phase === "ready"}
                    <Icon name="check" size={14} />
                    <span
                      >Ready{st.httpStatus
                        ? ` (HTTP ${st.httpStatus})`
                        : ""}</span
                    >
                  {:else if st.phase === "needsSignIn"}
                    <Icon name="info" size={14} />
                    <span>
                      Reachable — sign-in needed{st.httpStatus
                        ? ` (HTTP ${st.httpStatus})`
                        : ""}
                    </span>
                  {:else if st.phase === "unreachable"}
                    <Icon name="alert-triangle" size={14} />
                    <span>{st.error}</span>
                  {/if}
                </div>
              {/if}

              <div class="actions">
                <Button
                  variant="primary"
                  size="sm"
                  iconLeft="monitor"
                  loading={busy}
                  disabled={busy || isWeb}
                  onclick={() => void runAgent(agent, "canvas")}
                >
                  Open in canvas
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  iconLeft="play"
                  disabled={busy}
                  onclick={() => void runAgent(agent, "browser")}
                >
                  Open
                </Button>
                <span class="spacer"></span>
                <Button
                  variant="ghost"
                  size="sm"
                  iconOnly="pencil"
                  ariaLabel={`Edit ${agent.name}`}
                  title="Edit agent"
                  onclick={() => (form = { mode: "edit", agent })}
                />
                <Button
                  variant="ghost"
                  size="sm"
                  iconOnly="trash"
                  ariaLabel={`Delete ${agent.name}`}
                  title="Delete agent"
                  onclick={() => (confirmTarget = agent)}
                />
              </div>
            </article>
          {/each}
        </div>
      {/if}
    </div>
  </div>
</div>

{#if form}
  <AgentFormDialog
    mode={form.mode}
    agent={form.agent}
    draft={form.draft ?? null}
    forwards={$forwards}
    onSaved={onAgentSaved}
    onClose={() => (form = null)}
  />
{/if}

{#if confirmTarget}
  <ConfirmDialog
    title="Delete agent?"
    confirmLabel="Delete"
    busy={deleting}
    onConfirm={() => void confirmDelete()}
    onClose={() => (confirmTarget = null)}
  >
    Delete “{confirmTarget.name}”? Any open canvas for it closes. Its tunnel
    configuration, if any, is kept in Connections.
  </ConfirmDialog>
{/if}

<style>
  .agents {
    display: flex;
    height: 100%;
    min-width: 0;
    min-height: 0;
    background: var(--bg);
  }
  .rail {
    box-sizing: border-box;
    flex: none;
    width: 184px;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding: var(--sp-2);
    gap: var(--sp-2);
    border-right: var(--border-w) solid var(--divider);
    background: var(--surface);
    transition: width var(--dur-fast) var(--ease-standard);
  }
  .rail.collapsed {
    width: 52px;
    align-items: center;
    padding: var(--sp-2) var(--sp-1);
  }
  .rail-head {
    display: flex;
    align-items: center;
    gap: var(--sp-1);
    min-height: 30px;
  }
  .rail.collapsed .rail-head {
    flex-direction: column;
    justify-content: center;
    gap: var(--sp-2);
  }
  .rail-title {
    flex: 1;
    min-width: 0;
    margin: 0;
    padding-left: var(--sp-1);
    font-size: var(--fs-body-sm);
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-3);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .icon-btn {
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
  .icon-btn:hover {
    background: var(--hover);
    color: var(--text);
  }
  .icon-btn.on {
    background: var(--active);
    color: var(--accent-text);
  }
  .icon-btn:focus-visible,
  .agent-row:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: 1px;
  }
  .collapse-icon {
    display: flex;
    transform: rotate(90deg);
    transition: transform var(--dur-fast) var(--ease-standard);
  }
  .rail.collapsed .collapse-icon {
    transform: rotate(-90deg);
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
  .agent-row {
    box-sizing: border-box;
    width: 100%;
    height: 36px;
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
  .agent-row:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .agent-row.active {
    background: var(--active);
    border-color: var(--border);
    color: var(--text);
  }
  .rail.collapsed .agent-row {
    width: 36px;
    justify-content: center;
    padding: 0;
  }
  .agent-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-body-sm);
  }
  .current-mark {
    flex: none;
    display: flex;
    color: var(--accent-text);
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
    animation: agent-dot-pulse 1.2s ease-in-out infinite;
  }
  @keyframes agent-dot-pulse {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.3;
    }
  }
  .rail-foot {
    display: flex;
    flex-wrap: wrap;
    gap: 2px;
    width: 100%;
    padding-top: var(--sp-2);
    border-top: var(--border-w) solid var(--divider);
  }
  .rail.collapsed .rail-foot {
    flex-direction: column;
    align-items: center;
  }
  .main {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .linkbar {
    box-sizing: border-box;
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: var(--sp-2) var(--sp-3);
    border-bottom: var(--border-w) solid var(--divider);
    background: var(--surface);
    color: var(--text-2);
  }
  .linkbar.signin {
    background: var(--status-pending-bg);
    color: var(--status-pending-fg);
    border-bottom-color: var(--border);
  }
  .link-hint {
    flex: none;
    max-width: 220px;
    font-size: var(--fs-body-sm);
    line-height: 1.3;
  }
  .url-field {
    flex: 1;
    min-width: 140px;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    height: 32px;
    padding: 0 var(--sp-2);
    background: var(--surface);
    border: var(--border-w) solid var(--border);
    border-radius: var(--radius-sm);
    color: var(--text-3);
  }
  .url-field:focus-within {
    border-color: var(--accent);
    box-shadow: 0 0 0 3px var(--focus-ring-halo);
  }
  .url {
    flex: 1;
    min-width: 0;
    height: 100%;
    background: transparent;
    border: 0;
    outline: 0;
    color: var(--text);
    font-family: var(--font-mono);
    font-size: var(--fs-mono-sm);
  }
  .error {
    flex: none;
    display: flex;
    align-items: flex-start;
    gap: var(--sp-2);
    padding: var(--sp-2) var(--sp-3);
    background: var(--status-error-bg);
    color: var(--status-error-fg);
    font-size: var(--fs-body-sm);
    line-height: 1.4;
  }
  .stage {
    flex: 1;
    min-height: 0;
    min-width: 0;
    display: flex;
    overflow: hidden;
    background: var(--bg);
  }
  .pane {
    flex: 1;
    display: grid;
    place-items: center;
  }
  .pane-note {
    font-size: var(--fs-body-sm);
    color: var(--text-3);
  }
  .empty {
    flex: 1;
    max-width: 440px;
    margin: auto;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--sp-3);
    padding: var(--sp-7);
    text-align: center;
    color: var(--text-2);
  }
  .lead {
    margin: 0;
    font-size: var(--fs-body);
    font-weight: 600;
    color: var(--text);
  }
  .hint {
    margin: 0 0 var(--sp-2);
    font-size: var(--fs-body-sm);
    color: var(--text-2);
  }
  .list {
    box-sizing: border-box;
    flex: 1;
    min-height: 0;
    min-width: 0;
    overflow: auto;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(250px, 1fr));
    align-content: start;
    gap: var(--sp-4);
    padding: var(--sp-4);
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    padding: var(--sp-4);
    border: var(--border-w) solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    min-width: 0;
  }
  .card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-2);
  }
  .card-name {
    margin: 0;
    font-size: var(--fs-title-sm);
    line-height: var(--lh-title-sm);
    font-weight: 600;
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .kind {
    flex: none;
    padding: 2px var(--sp-2);
    border-radius: var(--radius-full);
    background: var(--accent-subtle);
    color: var(--accent-text);
    font-size: var(--fs-body-sm);
    font-weight: 600;
  }
  .meta {
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
  }
  .meta div {
    display: flex;
    gap: var(--sp-2);
    align-items: baseline;
    min-width: 0;
  }
  .meta dt {
    flex: none;
    font-size: var(--fs-body-sm);
    color: var(--text-3);
    min-width: 52px;
  }
  .meta dd {
    margin: 0;
    min-width: 0;
    font-size: var(--fs-body-sm);
    color: var(--text-2);
    overflow-wrap: anywhere;
  }
  .meta .mono {
    font-family: var(--font-mono);
    font-size: var(--fs-mono-sm);
  }
  .state {
    display: flex;
    align-items: flex-start;
    gap: var(--sp-2);
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--radius-sm);
    font-size: var(--fs-body-sm);
    line-height: 1.4;
  }
  .state.ok {
    background: var(--status-connected-bg);
    color: var(--status-connected-fg);
  }
  .state.warn {
    background: var(--status-pending-bg);
    color: var(--status-pending-fg);
  }
  .state.bad {
    background: var(--status-error-bg);
    color: var(--status-error-fg);
  }
  .actions {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    flex-wrap: wrap;
  }
  .spacer {
    flex: 1;
  }
</style>
