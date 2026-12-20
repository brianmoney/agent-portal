<script lang="ts">
  /**
   * Agents view (SPIKE): proves the desktop canvas host — a native child webview
   * loaded with a loopback agent URL and positioned over the pane below. Real
   * agent records / launch orchestration replace the manual URL field in M1/M2
   * (PLAN.md §4). The page itself is never iframed.
   */
  import { onDestroy, onMount } from "svelte";
  import { canvasHost } from "../canvas";
  import type { CanvasBounds } from "../types";
  import { isWeb } from "../runtime";
  import Button from "../components/ui/Button.svelte";
  import Icon from "../components/ui/Icon.svelte";

  // The step-0 test agent (`node scripts/spike-dummy.mjs`, started together by
  // `scripts/dev-spike.ps1`). Real DSH/OpenCode URLs replace this in M1.
  const DEFAULT_URL = "http://127.0.0.1:43181/";

  let url = $state(DEFAULT_URL);
  let pane = $state<HTMLDivElement | null>(null);
  let open = $state(false);
  let busy = $state(false);
  let error = $state("");

  function measure(): CanvasBounds | null {
    if (!pane) return null;
    const r = pane.getBoundingClientRect();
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

  async function openCanvas(): Promise<void> {
    if (!canvasHost) {
      error = "The canvas is only available in the desktop app.";
      return;
    }
    const b = measure();
    if (!b) {
      error = "The canvas pane has no size yet.";
      return;
    }
    error = "";
    busy = true;
    try {
      await canvasHost.open(url.trim(), b);
      open = true;
    } catch (e) {
      error = message(e);
      open = false;
    } finally {
      busy = false;
    }
  }

  async function reload(): Promise<void> {
    if (!canvasHost || !open) return;
    error = "";
    try {
      await canvasHost.navigate(url.trim());
    } catch (e) {
      error = message(e);
    }
  }

  async function closeCanvas(): Promise<void> {
    if (!canvasHost) return;
    error = "";
    try {
      await canvasHost.close();
    } catch (e) {
      error = message(e);
    } finally {
      open = false;
    }
  }

  let observer: ResizeObserver | null = null;
  const onWindowResize = (): void => void syncBounds();

  onMount(() => {
    observer = new ResizeObserver(() => void syncBounds());
    if (pane) observer.observe(pane);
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
      Spike canvas — a native child webview over the tunnel engine. Loopback
      URLs only; a missing scheme defaults to http://.
    </p>
  </header>

  <div class="bar">
    <div class="url-field">
      <Icon name="terminal" size={15} />
      <input
        class="url"
        bind:value={url}
        aria-label="Agent URL"
        placeholder="http://127.0.0.1:43080/"
        spellcheck="false"
        autocomplete="off"
        onkeydown={(e) => {
          if (e.key === "Enter") void (open ? reload() : openCanvas());
        }}
      />
    </div>
    {#if open}
      <Button
        variant="secondary"
        size="sm"
        iconLeft="play"
        onclick={() => void reload()}
      >
        Reload
      </Button>
      <Button
        variant="secondary"
        size="sm"
        iconLeft="x"
        onclick={() => void closeCanvas()}
      >
        Close
      </Button>
    {:else}
      <Button
        variant="primary"
        size="sm"
        iconLeft="monitor"
        loading={busy}
        disabled={busy || isWeb}
        onclick={() => void openCanvas()}
      >
        Open in canvas
      </Button>
    {/if}
  </div>

  {#if isWeb}
    <div class="error" role="alert">
      <Icon name="alert-triangle" size={14} />
      <span>The canvas is only available in the desktop app.</span>
    </div>
  {/if}
  {#if error}
    <div class="error" role="alert">
      <Icon name="alert-triangle" size={14} />
      <span>{error}</span>
    </div>
  {/if}

  <div class="canvas-wrap">
    <div class="pane" class:open bind:this={pane}>
      {#if !open}
        <div class="placeholder">
          <Icon name="monitor" size={28} />
          <p class="lead">Open a loopback agent URL in the native canvas.</p>
          <p class="hint">
            The agent loads in its own webview — not an iframe — so cookies,
            WebSockets and sign-in behave as in a browser. Paste a token /
            pairing URL and reload to sign in.
          </p>
        </div>
      {/if}
    </div>
  </div>
</div>

<style>
  .agents {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 0;
    min-height: 0;
    padding: var(--sp-7) var(--sp-8) var(--sp-8);
    gap: var(--sp-4);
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
    gap: var(--sp-3);
  }
  .url-field {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    height: var(--hit-min);
    padding: 0 var(--sp-4);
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
  .error {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: var(--sp-3) var(--sp-4);
    border-radius: var(--radius-sm);
    background: var(--status-error-bg);
    color: var(--status-error-fg);
    font-size: var(--fs-body-sm);
  }
  .canvas-wrap {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .pane {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    border: var(--border-w) solid var(--divider);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  .placeholder {
    max-width: 420px;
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
    color: var(--text);
  }
  .hint {
    margin: 0;
    font-size: var(--fs-body-sm);
    color: var(--text-2);
  }
</style>
