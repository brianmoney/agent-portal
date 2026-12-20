<script lang="ts">
  /**
   * Agents view (PLAN.md §4): the launcher cards and the native canvas host.
   * Clicking an agent runs `prepare_agent` (connect its forward if any, wait,
   * probe its health path), then opens the returned loopback URL in the native
   * child webview — or in the system browser via "Open". The agent page is
   * never iframed; a token / sign-in link is pasted in the bar above at
   * runtime and never saved.
   */
  import { onDestroy, onMount } from "svelte";
  import type {
    AgentConfig,
    AgentInput,
    AgentKind,
    ForwardStatus,
  } from "../types";
  import { agents, agentDraft } from "../stores/agents";
  import { forwards } from "../stores/forwards";
  import { canvasHost } from "../canvas";
  import { isWeb } from "../runtime";
  import { deleteAgent, openAgentUrl, prepareAgent } from "../ipc";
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
  let launchState = $state<Record<string, LaunchState>>({});

  let open = $state(false);
  let activeId = $state<string | null>(null);
  let canvasUrl = $state("");
  let canvasError = $state("");
  let launchingId = $state<string | null>(null);

  let stage = $state<HTMLDivElement | null>(null);
  let observer: ResizeObserver | null = null;

  const activeAgent = $derived($agents.find((a) => a.id === activeId) ?? null);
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
    if (!open || !canvasHost) return;
    const b = measure();
    if (!b) return;
    try {
      await canvasHost.setBounds(b);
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
  }

  async function openCanvasFor(
    id: string,
    openUrl: string,
    baseUrl: string,
  ): Promise<void> {
    if (!canvasHost) {
      canvasError = "The canvas is only available in the desktop app.";
      return;
    }
    const b = measure();
    if (!b) {
      canvasError = "The canvas pane has no size yet.";
      return;
    }
    canvasError = "";
    try {
      await canvasHost.open(openUrl, b);
      activeId = id;
      // Show the saved base URL in the bar; a one-time pairing link is
      // already loaded and must not be kept around for a later Reload.
      canvasUrl = baseUrl;
      open = true;
    } catch (e) {
      canvasError = message(e);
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
      // A pasted pairing link is being loaded now, so the agent is signed in
      // (or redirecting to its signed-in page): don't show the yellow
      // "sign-in needed" hint for it.
      const needsSignIn =
        res.agentStatus === "needsSignIn" && pairingUrl === null;
      launchState = {
        ...launchState,
        [agent.id]: {
          phase: needsSignIn ? "needsSignIn" : "ready",
          url: res.url,
          tunnelStatus: res.tunnelStatus,
          httpStatus: res.httpStatus,
        },
      };
      const openUrl = pairingUrl ?? res.url;
      if (target === "browser") {
        await openAgentUrl(openUrl);
      } else {
        await openCanvasFor(agent.id, openUrl, res.url);
      }
    } catch (e) {
      launchState = {
        ...launchState,
        [agent.id]: { phase: "unreachable", error: message(e) },
      };
    } finally {
      launchingId = null;
    }
  }

  function onAgentSaved(agent: AgentConfig, pairingUrl: string | null): void {
    form = null;
    if (pairingUrl) {
      // "Add & open" / "Save & open": use the one-time pairing link now.
      void runAgent(agent, "canvas", pairingUrl);
    }
  }

  async function reloadCanvas(): Promise<void> {
    if (!canvasHost || !open) return;
    canvasError = "";
    try {
      await canvasHost.navigate(canvasUrl.trim());
      // The user loaded the address (e.g. a pasted pairing link) and the page
      // is working: the earlier sign-in hint must not linger.
      markActiveReady();
    } catch (e) {
      canvasError = message(e);
    }
  }

  async function openCanvasInBrowser(): Promise<void> {
    canvasError = "";
    try {
      await openAgentUrl(canvasUrl.trim());
      markActiveReady();
    } catch (e) {
      canvasError = message(e);
    }
  }

  async function closeCanvas(): Promise<void> {
    if (!canvasHost) return;
    canvasError = "";
    try {
      await canvasHost.close();
    } catch (e) {
      canvasError = message(e);
    } finally {
      open = false;
      activeId = null;
    }
  }

  async function confirmDelete(): Promise<void> {
    const target = confirmTarget;
    if (!target || deleting) return;
    deleting = true;
    try {
      if (activeId === target.id) {
        if (canvasHost && open) {
          await canvasHost.close().catch(() => {});
        }
        open = false;
        activeId = null;
      }
      await deleteAgent(target.id);
      const next = { ...launchState };
      delete next[target.id];
      launchState = next;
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
  });

  onDestroy(() => {
    observer?.disconnect();
    window.removeEventListener("resize", onWindowResize);
    if (open && canvasHost) void canvasHost.close().catch(() => {});
  });
</script>

<div class="agents">
  <header class="head">
    <h1 class="title">Agents</h1>
    <p class="subtitle">
      Open an agent's tunnel and load its UI in the native canvas. Loopback
      only; paste a base URL or a pairing link when adding an agent.
    </p>
  </header>

  {#if open}
    <div class="bar">
      {#if activeAgent}
        <span class="active-name">
          <Icon name="monitor" size={15} />
          {activeAgent.name}
        </span>
      {/if}
      <div class="url-field">
        <Icon name="terminal" size={15} />
        <input
          class="url"
          bind:value={canvasUrl}
          aria-label="Canvas URL (paste a sign-in or pairing link here)"
          placeholder="http://127.0.0.1:43080/"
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
        iconLeft="play"
        onclick={() => void reloadCanvas()}
      >
        Reload
      </Button>
      <Button
        variant="secondary"
        size="sm"
        iconLeft="plug"
        onclick={() => void openCanvasInBrowser()}
      >
        Open in browser
      </Button>
      <Button
        variant="secondary"
        size="sm"
        iconLeft="x"
        onclick={() => void closeCanvas()}
      >
        Close
      </Button>
    </div>
  {:else}
    <div class="bar">
      <Button
        variant="primary"
        size="sm"
        iconLeft="plus"
        onclick={() => (form = { mode: "add" })}
      >
        Add agent
      </Button>
      <span class="bar-hint">
        Or use “Create agent…” on a Connections row to copy its forward.
      </span>
    </div>
  {/if}

  {#if canvasError}
    <div class="error" role="alert">
      <Icon name="alert-triangle" size={14} />
      <span>{canvasError}</span>
    </div>
  {/if}
  {#if open && activeState?.phase === "needsSignIn"}
    <div class="signin" role="status">
      <Icon name="info" size={14} />
      <span>
        The agent is reachable but needs sign-in. Paste its token / pairing link
        in the URL field above and press Reload (or open the link in your
        browser). The hint clears once loaded; the link is never saved.
      </span>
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
    flex-direction: column;
    height: 100%;
    min-width: 0;
    min-height: 0;
    padding: var(--sp-7) var(--sp-7) var(--sp-6);
    gap: var(--sp-3);
  }
  .head {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
  }
  .title {
    margin: 0;
    font-size: var(--fs-title-lg);
    line-height: var(--lh-title-lg);
    font-weight: var(--fw-title-lg);
    letter-spacing: var(--tracking-tight);
    color: var(--text);
  }
  .subtitle {
    margin: 0;
    font-size: var(--fs-body-sm);
    color: var(--text-2);
  }
  .bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--sp-2);
    min-height: var(--hit-min);
  }
  .bar-hint {
    font-size: var(--fs-body-sm);
    color: var(--text-2);
  }
  .active-name {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    font-weight: 600;
    font-size: var(--fs-body-sm);
    color: var(--text);
    max-width: 200px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .url-field {
    flex: 1;
    min-width: 180px;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    height: var(--hit-min);
    padding: 0 var(--sp-3);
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
    font-size: var(--fs-mono);
  }
  .error,
  .signin {
    display: flex;
    align-items: flex-start;
    gap: var(--sp-2);
    padding: var(--sp-3) var(--sp-4);
    border-radius: var(--radius-sm);
    font-size: var(--fs-body-sm);
    line-height: 1.4;
  }
  .error {
    background: var(--status-error-bg);
    color: var(--status-error-fg);
  }
  .signin {
    background: var(--status-pending-bg);
    color: var(--status-pending-fg);
  }
  .stage {
    flex: 1;
    min-height: 0;
    min-width: 0;
    display: flex;
    border: var(--border-w) solid var(--divider);
    border-radius: var(--radius-md);
    background: var(--surface);
    overflow: hidden;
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
    flex: 1;
    min-height: 0;
    overflow: auto;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(270px, 1fr));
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
    background: var(--surface-2);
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
