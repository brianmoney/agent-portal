<!--
  AgentFormDialog — create or edit an agent launcher entry (PLAN.md §4.1).
  The URL saved here is the loopback BASE URL only; a token or sign-in link
  is pasted in the canvas at runtime and is never saved (PLAN.md §3.5).
-->
<script lang="ts">
  import type {
    AgentConfig,
    AgentInput,
    AgentKind,
    ForwardConfig,
  } from "../types";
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
    onClose: () => void;
  }

  const { mode, agent, draft = null, forwards, onClose }: Props = $props();

  // Dialog is remounted per open, so capturing the initial values once is
  // intentional (same pattern as GroupFormDialog).
  // svelte-ignore state_referenced_locally
  let name = $state(agent?.name ?? draft?.name ?? "");
  // svelte-ignore state_referenced_locally
  let kind = $state<AgentKind>(agent?.kind ?? draft?.kind ?? "web");
  // svelte-ignore state_referenced_locally
  let forwardId = $state(agent?.forwardId ?? draft?.forwardId ?? "");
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

  const forwardOptions = $derived([
    { value: "", label: "None — direct URL" },
    ...forwards.map((f) => ({
      value: f.id,
      label: `${f.name} — 127.0.0.1:${f.localPort}`,
    })),
  ]);

  const trimmed = $derived(name.trim());
  const canSave = $derived(
    trimmed !== "" && url.trim() !== "" && healthPath.trim() !== "" && !saving,
  );

  function chooseForward(value: string): void {
    forwardId = value;
    const f = forwards.find((x) => x.id === value);
    if (f) {
      url = `http://127.0.0.1:${f.localPort}/`;
    }
  }

  async function save(): Promise<void> {
    if (!canSave) return;
    saving = true;
    error = "";
    const input: AgentInput = {
      name: trimmed,
      kind,
      forwardId: forwardId === "" ? null : forwardId,
      url: url.trim(),
      healthPath: healthPath.trim() || "/",
    };
    try {
      if (mode === "add") {
        await createAgent(input);
        pushToast("Agent added", { tone: "success" });
      } else if (agent) {
        await updateAgent(agent.id, input);
        pushToast("Agent updated", { tone: "success" });
      }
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
        forward and waits for it before opening the agent. Choose “None” for an
        agent already reachable at a local address.
      </p>
    </div>

    <div class="row">
      <label class="lbl" for="agent-url">URL</label>
      <Input
        id="agent-url"
        bind:value={url}
        placeholder="http://127.0.0.1:43080/"
        mono
      />
      <p class="help">
        The agent’s base URL. Do not paste a token or sign-in link here — tokens
        are never saved; paste them in the canvas instead.
      </p>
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
        {mode === "add" ? "Add agent" : "Save"}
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
