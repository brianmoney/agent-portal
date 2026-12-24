<script lang="ts">
  /**
   * Agents view: the launcher cards and the native canvas stage. The agent
   * list and canvas tools live in the global left rail's Agents section; this
   * view only shows the stage (cards when no canvas is open, or the canvas
   * pane), a pairing-link bar when toggled, and the add/edit/delete dialogs.
   * Agent pages are never iframed; pairing links are used once in memory and
   * never saved.
   */
  import { onDestroy, onMount, tick } from "svelte";
  import { get } from "svelte/store";
  import type {
    AgentConfig,
    AgentInput,
    AgentKind,
    TunnelGroup,
  } from "../types";
  import {
    agents,
    agentDraft,
    agentAddRequested,
    agentEditRequest,
  } from "../stores/agents";
  import { forwards } from "../stores/forwards";
  import { groups } from "../stores/groups";
  import { updateGroup } from "../ipc";
  import { groupAgentSections } from "../agentGroups";
  import { groupColorVar } from "../ui/groupColors";
  import { canvasHost } from "../canvas";
  import { isAndroid, isWeb } from "../runtime";
  import {
    activeAgentId,
    agentLaunchState,
    agentLinkBarOpen,
    agentCanvasUrl,
    canvasError,
    launchingAgentIds,
    pendingAgentOpen,
    setCanvasBounds,
    setCanvasUrl,
    runAgent,
    switchToLoadedAgent,
    hideCanvasesForDialog,
    reshowActiveCanvas,
    handleAgentSaved,
    reloadActiveCanvas,
    teardownAgentCanvases,
    removeAgent,
    refreshAgentActivity,
    findAgent,
  } from "../agentWorkspace";
  import { pushToast } from "../ui/toast";
  import Button from "../components/ui/Button.svelte";
  import Icon from "../components/ui/Icon.svelte";
  import ConfirmDialog from "../components/ConfirmDialog.svelte";
  import AgentFormDialog from "../components/AgentFormDialog.svelte";

  const KIND_LABEL: Record<AgentKind, string> = {
    dsh: "DSH",
    opencode: "OpenCode",
    web: "Web",
  };

  let form = $state<{
    mode: "add" | "edit";
    agent?: AgentConfig;
    draft?: AgentInput | null;
  } | null>(null);
  let confirmTarget = $state<AgentConfig | null>(null);
  let deleting = $state(false);

  let stage = $state<HTMLDivElement | null>(null);
  let observer: ResizeObserver | null = null;

  // A Connections row's "Create agent…" opens the New agent dialog here.
  $effect(() => {
    const draft = $agentDraft;
    if (draft) {
      form = { mode: "add", draft };
      agentDraft.set(null);
    }
  });

  // The left rail's Agents + button requests the New agent dialog. The
  // request is a nonce payload (not a boolean): it survives the view being
  // unmounted while another view is active, so "+" works from any view.
  $effect(() => {
    if ($agentAddRequested) {
      agentAddRequested.set(null);
      hideCanvasesForDialog();
      form = { mode: "add" };
    }
  });

  // The left rail's agent "…" button requests the Edit agent dialog. The
  // native canvas webview sits above this DOM, so hide it first — otherwise
  // the dialog opens "under" the canvas and looks dead. It stays loaded and
  // re-shows when the dialog closes.
  $effect(() => {
    const req = $agentEditRequest;
    if (!req) return;
    agentEditRequest.set(null);
    void (async () => {
      await tick();
      const agent = findAgent(req.agentId);
      if (agent) {
        hideCanvasesForDialog();
        form = { mode: "edit", agent };
      }
    })();
  });

  // Agents share their groups with connections (PLAN.md §4). Cards are shown
  // under the same collapsible group sections as the left rail.
  const sections = $derived(groupAgentSections($agents, $groups));
  let ungroupedCollapsed = $state(false);

  async function toggleSection(group: TunnelGroup | null): Promise<void> {
    if (!group) {
      ungroupedCollapsed = !ungroupedCollapsed;
      return;
    }
    try {
      await updateGroup(group.id, {
        name: group.name,
        color: group.color,
        collapsed: !group.collapsed,
      });
    } catch (e) {
      pushToast(`Group update failed: ${message(e)}`, { tone: "error" });
    }
  }

  // The left rail's agent row asks this view to open/switch that agent.
  // Loaded canvases switch instantly (show only); a fresh agent goes through
  // the full prepare + load path inside `switchToLoadedAgent`.
  $effect(() => {
    const req = $pendingAgentOpen;
    if (!req) return;
    pendingAgentOpen.set(null);
    void (async () => {
      await tick();
      const agent = findAgent(req.agentId);
      if (!agent) return;
      if (get(activeAgentId) === agent.id) return;
      await switchToLoadedAgent(agent);
    })();
  });

  function measure() {
    if (!stage) return null;
    const r = stage.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return null;
    return { x: r.left, y: r.top, width: r.width, height: r.height };
  }

  async function syncBounds(): Promise<void> {
    const b = measure();
    setCanvasBounds(b);
    const id = get(activeAgentId);
    if (!id || !b || !canvasHost) return;
    try {
      await canvasHost.setBounds(id, b);
    } catch {
      // Canvas may be mid-close while the window is being torn down.
    }
  }

  function message(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  function forwardLabel(agent: AgentConfig): string {
    if (!agent.forwardId) return "Direct URL";
    const f = $forwards.find((x) => x.id === agent.forwardId);
    return f ? `via ${f.name}` : "forward missing";
  }

  function onAgentSaved(agent: AgentConfig, pairingUrl: string | null): void {
    // Clear the form before handling the save: `handleAgentSaved` may launch
    // the canvas (pairing link), and an open dialog would stay over it.
    form = null;
    handleAgentSaved(agent, pairingUrl);
    // No-pairing save: the dialog was covering the canvas (which was hidden
    // for it); put it back. The pairing path launches through
    // `openCanvasFor`, which re-shows it.
    if (!pairingUrl) reshowActiveCanvas();
  }

  /** Close the add/edit dialog and put the (hidden) canvas back on top. */
  function closeForm(): void {
    form = null;
    reshowActiveCanvas();
  }

  async function confirmDelete(): Promise<void> {
    const target = confirmTarget;
    if (!target || deleting) return;
    deleting = true;
    try {
      await removeAgent(target.id);
      pushToast("Agent deleted", { tone: "success" });
      confirmTarget = null;
    } catch (e) {
      pushToast(`Delete failed: ${message(e)}`, { tone: "error" });
    } finally {
      deleting = false;
    }
  }

  const onWindowResize = (): void => void syncBounds();

  onMount(() => {
    observer = new ResizeObserver(() => void syncBounds());
    if (stage) observer.observe(stage);
    window.addEventListener("resize", onWindowResize);
    void syncBounds();
    void refreshAgentActivity();
  });

  onDestroy(() => {
    observer?.disconnect();
    window.removeEventListener("resize", onWindowResize);
    teardownAgentCanvases();
  });
</script>

<div class="agents">
  {#if $activeAgentId && $agentLinkBarOpen}
    <div class="linkbar" role="status">
      <span class="link-hint">
        Paste a pairing / sign-in link (never saved).
      </span>
      <div class="url-field">
        <Icon name="key-round" size={14} />
        <input
          class="url"
          value={$agentCanvasUrl}
          oninput={(e) => setCanvasUrl(e.currentTarget.value)}
          aria-label="Pairing or sign-in link"
          placeholder="http://127.0.0.1:43080/?token=…"
          spellcheck="false"
          autocomplete="off"
          onkeydown={(e) => {
            if (e.key === "Enter") void reloadActiveCanvas();
          }}
        />
      </div>
      <Button
        variant="secondary"
        size="sm"
        iconLeft="refresh-cw"
        onclick={() => void reloadActiveCanvas()}
      >
        Load
      </Button>
    </div>
  {/if}

  {#if $canvasError}
    <div class="error" role="alert">
      <Icon name="alert-triangle" size={14} />
      <span>{$canvasError}</span>
    </div>
  {/if}
  {#if isWeb}
    <div class="error" role="alert">
      <Icon name="alert-triangle" size={14} />
      <span>The canvas is only available in the desktop app.</span>
    </div>
  {/if}

  <div class="stage" bind:this={stage}>
    {#if $activeAgentId}
      <div class="pane">
        <span class="pane-note">Agent canvas open</span>
      </div>
    {:else if $agents.length === 0}
      <div class="empty">
        <Icon name="monitor" size={28} />
        <p class="lead">No agents yet</p>
        <p class="hint">
          Add an agent for a local or tunneled web UI (DSH, OpenCode, or any
          HTTP agent). Paste its base URL or any pairing / sign-in link: only
          the base URL is saved, and the link opens it once.
        </p>
        <Button
          variant="primary"
          iconLeft="plus"
          onclick={() => {
            hideCanvasesForDialog();
            form = { mode: "add" };
          }}
        >
          Add your first agent
        </Button>
      </div>
    {:else}
      <div class="list">
        {#each sections as section (section.group?.id ?? "__ungrouped__")}
          {@const group = section.group}
          {@const collapsed = group ? group.collapsed : ungroupedCollapsed}
          <section
            class="group-section"
            aria-label={group?.name ?? "Ungrouped"}
          >
            {#if group || $groups.length > 0}
              <button
                type="button"
                class="group-toggle"
                aria-expanded={!collapsed}
                onclick={() => void toggleSection(group)}
              >
                <span class="group-chev" class:collapsed aria-hidden="true">
                  <Icon name="chevron-down" size={14} />
                </span>
                {#if group}
                  <span
                    class="group-swatch"
                    style="background: {groupColorVar(group.color)}"
                    aria-hidden="true"
                  ></span>
                {/if}
                <span class="group-name">{group?.name ?? "Ungrouped"}</span>
                <span class="group-count">{section.agents.length}</span>
              </button>
            {/if}

            {#if !collapsed}
              <div class="cards">
                {#each section.agents as agent (agent.id)}
                  {@const st = $agentLaunchState[agent.id]}
                  {@const busy = $launchingAgentIds[agent.id] === true}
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
                        {isAndroid ? "Open" : "Open in canvas"}
                      </Button>
                      {#if !isAndroid}
                        <Button
                          variant="secondary"
                          size="sm"
                          iconLeft="play"
                          disabled={busy}
                          onclick={() => void runAgent(agent, "browser")}
                        >
                          Open
                        </Button>
                      {/if}
                      <span class="spacer"></span>
                      <Button
                        variant="ghost"
                        size="sm"
                        iconOnly="pencil"
                        ariaLabel={`Edit ${agent.name}`}
                        title="Edit agent"
                        onclick={() => {
                          hideCanvasesForDialog();
                          form = { mode: "edit", agent };
                        }}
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
          </section>
        {/each}
      </div>
    {/if}
  </div>
</div>

{#if form}
  <AgentFormDialog
    mode={form.mode}
    agent={form.agent}
    draft={form.draft ?? null}
    forwards={$forwards}
    groups={$groups}
    onSaved={onAgentSaved}
    onClose={closeForm}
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
    Delete “{confirmTarget.name}”? Its canvas closes and its launcher entry is
    removed. Its tunnel configuration, if any, is kept in Connections.
  </ConfirmDialog>
{/if}

<style>
  .agents {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 0;
    min-height: 0;
    background: var(--bg);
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
    display: flex;
    flex-direction: column;
    gap: var(--sp-5);
    padding: var(--sp-4);
  }
  .group-section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }
  .group-toggle {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    align-self: flex-start;
    max-width: 100%;
    padding: var(--sp-1) var(--sp-2);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
    font-size: var(--fs-body-sm);
    font-weight: 600;
  }
  .group-toggle:hover {
    background: var(--hover);
    color: var(--text);
  }
  .group-toggle:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: 1px;
  }
  .group-chev {
    flex: none;
    display: grid;
    place-items: center;
    color: var(--text-3);
    transition: transform var(--dur-fast) var(--ease-standard);
  }
  .group-chev.collapsed {
    transform: rotate(-90deg);
  }
  .group-swatch {
    flex: none;
    width: 9px;
    height: 9px;
    border-radius: 2px;
  }
  .group-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .group-count {
    flex: none;
    font-family: var(--font-mono);
    font-size: var(--fs-mono-sm);
    color: var(--text-3);
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(250px, 1fr));
    align-content: start;
    gap: var(--sp-4);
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
