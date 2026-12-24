<!--
  AgentFormDialog — create or edit an agent launcher entry (PLAN.md §4.1).
  The URL field accepts an agent base URL (loopback or a tailnet host) or any
  pasted pairing / sign-in link: only the base URL is saved; a pairing link is
  used once to open the agent and is never persisted (PLAN.md §3.5).
-->
<script lang="ts">
  import type {
    AgentConfig,
    AgentInput,
    AgentKind,
    ForwardConfig,
    TunnelGroup,
  } from "../types";
  import { serveUrlForForward, splitAgentUrl } from "../agentUrl";
  import { createAgent, updateAgent } from "../ipc";
  import { pushToast } from "../ui/toast";
  import Dialog from "./ui/Dialog.svelte";
  import Button from "./ui/Button.svelte";
  import Input from "./ui/Input.svelte";
  import Select from "./ui/Select.svelte";

  interface Props {
    mode: "add" | "edit";
    agent?: AgentConfig;
    /** Prefill from a Connections row's "Create agent…" action. */
    draft?: AgentInput | null;
    forwards: ForwardConfig[];
    /** Shared tunnel groups (same groups as connections; PLAN.md §4). */
    groups?: TunnelGroup[];
    /** Called after a successful save; `pairingUrl` is never persisted. */
    onSaved?: (agent: AgentConfig, pairingUrl: string | null) => void;
    onClose: () => void;
  }

  const {
    mode,
    agent,
    draft = null,
    forwards,
    groups = [],
    onSaved,
    onClose,
  }: Props = $props();

  // Dialog is remounted per open, so capturing the initial values once is
  // intentional (same pattern as GroupFormDialog).
  // svelte-ignore state_referenced_locally
  let name = $state(agent?.name ?? draft?.name ?? "");
  // svelte-ignore state_referenced_locally
  let kind = $state<AgentKind>(agent?.kind ?? draft?.kind ?? "web");
  // svelte-ignore state_referenced_locally
  let forwardId = $state(agent?.forwardId ?? draft?.forwardId ?? "");
  // Shared group; a new/draft agent inherits its chosen forward's group.
  // svelte-ignore state_referenced_locally
  let groupId = $state(
    agent
      ? (agent?.groupId ?? "")
      : (draft?.groupId ??
          forwards.find((f) => f.id === (draft?.forwardId ?? ""))?.groupId ??
          ""),
  );
  // svelte-ignore state_referenced_locally
  let url = $state(agent?.url ?? draft?.url ?? "");
  // svelte-ignore state_referenced_locally
  let healthPath = $state(agent?.healthPath ?? draft?.healthPath ?? "/");

  let saving = $state(false);
  let error = $state("");

  const kindOptions: { value: AgentKind; label: string }[] = [
    { value: "dsh", label: "DSH" },
    { value: "opencode", label: "OpenCode" },
    { value: "web", label: "Web agent" },
  ];

  const groupOptions = $derived([
    { value: "", label: "Ungrouped" },
    ...[...groups]
      .sort((a, b) => a.order - b.order || a.name.localeCompare(b.name))
      .map((g) => ({ value: g.id, label: g.name })),
  ]);

  const forwardOptions = $derived([
    { value: "", label: "None — direct URL" },
    ...forwards.map((f) => ({
      value: f.id,
      label: `${f.name} — 127.0.0.1:${f.localPort}`,
    })),
  ]);

  const selectedForward = $derived(
    forwards.find((f) => f.id === forwardId) ?? null,
  );
  const serveUrl = $derived(
    selectedForward ? serveUrlForForward(selectedForward) : null,
  );

  const split = $derived(splitAgentUrl(url));
  const hasPairing = $derived(split.pairing !== null);
  const urlInvalid = $derived(url.trim() !== "" && split.invalid);
  const trimmed = $derived(name.trim());
  const canSave = $derived(
    trimmed !== "" &&
      !split.invalid &&
      split.base !== "" &&
      healthPath.trim() !== "" &&
      !saving,
  );

  function chooseForward(value: string): void {
    forwardId = value;
    const f = forwards.find((x) => x.id === value);
    if (f) {
      url = `http://127.0.0.1:${f.localPort}/`;
      // Agents share groups with connections: inherit the forward's group.
      groupId = f.groupId ?? "";
    }
  }

  async function save(): Promise<void> {
    if (!canSave) return;
    saving = true;
    error = "";
    const input: AgentInput = {
      name: trimmed,
      kind,
      groupId,
      forwardId: forwardId === "" ? null : forwardId,
      url: split.base,
      healthPath: healthPath.trim() || "/",
    };
    try {
      let saved: AgentConfig;
      if (mode === "add") {
        saved = await createAgent(input);
        pushToast("Agent added", { tone: "success" });
      } else if (agent) {
        saved = await updateAgent(agent.id, input);
        pushToast("Agent updated", { tone: "success" });
      } else {
        onClose();
        return;
      }
      onSaved?.(saved, split.pairing);
      onClose();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
      saving = false;
    }
  }

  function onKeydown(e: KeyboardEvent): void {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      void save();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<Dialog title={mode === "add" ? "New agent" : "Edit agent"} {onClose}>
  <form
    class="form"
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    <div class="row">
      <label class="lbl" for="agent-name">Name</label>
      <Input
        id="agent-name"
        bind:value={name}
        placeholder="e.g. DSH — knowledge-forge"
        autofocus
      />
    </div>

    <div class="row">
      <label class="lbl" for="agent-kind">Kind</label>
      <Select
        id="agent-kind"
        ariaLabel="Agent kind"
        value={kind}
        options={kindOptions}
        onchange={(v) => (kind = v)}
      />
    </div>

    <div class="row">
      <label class="lbl" for="agent-forward">Tunnel forward</label>
      <Select
        id="agent-forward"
        ariaLabel="Tunnel forward"
        value={forwardId}
        options={forwardOptions}
        onchange={chooseForward}
      />
      <p class="help">
        Picked when the agent runs on another host. The portal connects this
        forward and waits for it before opening the agent. Choosing a forward
        with a group gives the agent the same group. Choose “None” for an agent
        already reachable at a local address.
      </p>
      {#if serveUrl}
        <p class="help serve" role="status">
          Tailscale Serve: <span class="mono">{serveUrl}</span> — on tunnel start
          the portal ensures this HTTPS address proxies to the agent on the host.
          On the phone, add this agent as a direct agent with this URL (no forward)
          to open it without SSH credentials.
        </p>
      {/if}
    </div>

    <div class="row">
      <label class="lbl" for="agent-group">Group</label>
      <Select
        id="agent-group"
        ariaLabel="Group"
        value={groupId}
        options={groupOptions}
        onchange={(v) => (groupId = v)}
      />
      <p class="help">
        Shared with connections. Groups are collapsible in the left menu.
      </p>
    </div>

    <div class="row">
      <label class="lbl" for="agent-url">URL or pairing link</label>
      <Input
        id="agent-url"
        bind:value={url}
        placeholder="http://127.0.0.1:43080/ or https://<host>/app/pair#…"
        invalid={urlInvalid}
        errorText={urlInvalid
          ? "Enter an http(s) URL with a port (loopback) or a pairing link, e.g. https://<tailnet-host>/app/pair#…, ?token=…, /auth/connect/…"
          : undefined}
        mono
      />
      {#if hasPairing}
        <p class="help pairing" role="status">
          Pairing / sign-in link detected. It will open once to sign in and is
          never saved; the saved URL will be <span class="mono"
            >{split.base}</span
          >.
        </p>
      {:else}
        <p class="help">
          The agent’s base URL (loopback, or its tailnet host), or paste any
          pairing link: DSH <code>?token=…</code>, OpenCode
          <code>/auth/connect/…</code>, lan-pair
          <code>/pair-accept?pair=…</code>, ohmydsh phone-pair
          <code>/app/pair#&lt;code&gt;</code>, or the
          <code>ohmydsh://pair?…</code> QR link. Only the base URL is saved — tokens
          are never stored.
        </p>
      {/if}
    </div>

    <div class="row">
      <label class="lbl" for="agent-health">Health path</label>
      <Input id="agent-health" bind:value={healthPath} placeholder="/" mono />
      <p class="help">
        Asked once to decide whether the agent is ready or needs sign-in.
      </p>
    </div>

    {#if error}
      <p class="error" role="alert">{error}</p>
    {/if}

    <footer class="foot">
      <Button variant="ghost" onclick={onClose}>Cancel</Button>
      <Button
        variant="primary"
        type="submit"
        loading={saving}
        disabled={!canSave}
        iconLeft="check"
      >
        {mode === "add"
          ? hasPairing
            ? "Add & open"
            : "Add agent"
          : hasPairing
            ? "Save & open"
            : "Save"}
      </Button>
    </footer>
  </form>
</Dialog>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
    min-width: min(420px, 80vw);
  }
  .row {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
  }
  .lbl {
    font-size: var(--fs-body-sm);
    font-weight: 600;
    color: var(--text-2);
  }
  .help {
    margin: var(--sp-1) 0 0;
    font-size: var(--fs-body-sm);
    color: var(--text-3);
    line-height: 1.4;
  }
  .help.pairing {
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--radius-sm);
    background: var(--status-pending-bg);
    color: var(--status-pending-fg);
  }
  .help.serve {
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--radius-sm);
    background: var(--status-pending-bg);
    color: var(--status-pending-fg);
  }
  .mono {
    font-family: var(--font-mono);
    font-size: var(--fs-mono-sm);
    overflow-wrap: anywhere;
  }
  .error {
    margin: 0;
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--radius-sm);
    background: var(--status-error-bg);
    color: var(--status-error-fg);
    font-size: var(--fs-body-sm);
  }
  .foot {
    display: flex;
    justify-content: flex-end;
    gap: var(--sp-2);
    padding-top: var(--sp-2);
  }
</style>
