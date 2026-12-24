<script lang="ts">
  import { pickIdentityFile } from "../platform";
  import { isWeb } from "../runtime";
  import type { ForwardConfig, ForwardInput, HostKeyPin } from "../types";
  import {
    validateForwardForm,
    isFormValid,
    resolveUsername,
    variableToken,
    endpointKey,
    type ForwardFormField,
    type ForwardFormValues,
  } from "../validation";
  import {
    createForward,
    updateForward,
    allowVariableEndpoint,
    setForwardPassword,
    clearForwardPassword,
    forgetHostKey,
  } from "../ipc";
  import { keychainUnavailable } from "../stores/settings";
  import { groups } from "../stores/groups";
  import { forwards } from "../stores/forwards";
  import {
    variables,
    plainVariables,
    secretVariables,
  } from "../stores/variables";
  import { pushToast } from "../ui/toast";
  import { formatPinnedAt } from "../ui/format";
  import Dialog from "./ui/Dialog.svelte";
  import Button from "./ui/Button.svelte";
  import Input from "./ui/Input.svelte";
  import Select from "./ui/Select.svelte";
  import SegmentedControl from "./ui/SegmentedControl.svelte";
  import TagPill from "./ui/TagPill.svelte";
  import Toggle from "./ui/Toggle.svelte";
  import HostKeyFingerprint from "./HostKeyFingerprint.svelte";
  import { tick } from "svelte";
  import { SvelteSet } from "svelte/reactivity";

  interface Props {
    mode: "add" | "edit";
    forward?: ForwardConfig;
    onClose: () => void;
    onSaved?: () => void;
  }

  const { mode, forward, onClose, onSaved }: Props = $props();

  type Tab = "general" | "advanced";
  type Auth = "password" | "identity" | "variable";

  let tab = $state<Tab>("general");
  let saving = $state(false);
  let submitted = $state(false);
  let shake = $state(false);
  let confirmDiscard = $state(false);
  // Reactive set: `showErr` only reads `errors` once a field is touched, so
  // the touch itself has to be tracked for a live inline error to appear.
  const touched = new SvelteSet<ForwardFormField>();

  // --- Field state (strings for inputs; numbers parsed for validation) ---
  // The dialog is remounted per open, so `forward` never changes across its
  // life — capturing its initial values once is intentional.
  // svelte-ignore state_referenced_locally
  const c = forward;
  let name = $state(c?.name ?? "");
  let sshHost = $state(c?.sshHost ?? "");
  let sshPort = $state(String(c?.sshPort ?? 22));
  let sshUsername = $state(c?.sshUsername ?? "");
  // A password variable wins: the backend refuses it alongside an identity.
  const initialAuth: Auth = c?.passwordVariable
    ? "variable"
    : c?.identityFilePath
      ? "identity"
      : "password";
  let authMode = $state<Auth>(initialAuth);
  let identityFilePath = $state(c?.identityFilePath ?? "");
  let passwordVariable = $state(c?.passwordVariable ?? "");
  let password = $state("");
  let localBindAddress = $state(c?.localBindAddress ?? "127.0.0.1");
  let localPort = $state(c ? String(c.localPort) : "");
  let remoteHost = $state(c?.remoteHost ?? "");
  let remotePort = $state(c ? String(c.remotePort) : "");
  let keepAliveIntervalSec = $state(String(c?.keepAliveIntervalSec ?? 30));
  let keepAliveMaxCount = $state(String(c?.keepAliveMaxCount ?? 5));
  let startTailscaleServe = $state(c?.startTailscaleServe ?? false);
  let groupId = $state<string | null>(c?.groupId ?? null);
  let tags = $state<string[]>(c?.tags ? [...c.tags] : []);
  let tagDraft = $state("");

  const hadStoredPassword = c?.hasStoredPassword ?? false;

  // --- Host key pin (edit mode only, read-only; spec 03 §23) ---
  // The store follows `forwards://changed`, so a pin that lands (first
  // connection) or goes (forget) while the form is open shows up live. The
  // override covers the gap between `forget_host_key` resolving and that
  // event; it stops applying as soon as the store's copy changes.
  const liveForward = $derived(
    c ? $forwards.find((f) => f.id === c.id) : undefined,
  );
  // Raw: a deep $state would proxy `base`, and the identity check below
  // would never match the store's object again.
  let pinOverride = $state.raw<{
    pin: HostKeyPin | null;
    base: ForwardConfig | undefined;
  } | null>(null);
  const pin = $derived.by((): HostKeyPin | null => {
    if (pinOverride && pinOverride.base === liveForward) return pinOverride.pin;
    // A `null` pin in the store is an answer ("not pinned"), not a miss: only
    // fall back to the mount-time copy when the store has no such forward.
    if (liveForward) return liveForward.hostKey ?? null;
    return c?.hostKey ?? null;
  });
  let confirmForget = $state(false);
  let forgetting = $state(false);
  let hkSection: HTMLDivElement | undefined = $state();
  let forgetBtnWrap: HTMLSpanElement | undefined = $state();
  let keepKeyBtn: HTMLButtonElement | undefined = $state();
  // Editing host/port means the backend drops the pin on save.
  const serverChanged = $derived(
    !!c &&
      (sshHost.trim() !== c.sshHost || sshPort.trim() !== String(c.sshPort)),
  );

  async function openForget(): Promise<void> {
    confirmForget = true;
    await tick();
    keepKeyBtn?.focus(); // safe default, like every confirm (spec §9)
  }

  async function cancelForget(): Promise<void> {
    confirmForget = false;
    await tick();
    forgetBtnWrap?.querySelector("button")?.focus();
  }

  async function forget(): Promise<void> {
    if (!c || forgetting) return;
    forgetting = true;
    try {
      const updated = await forgetHostKey(c.id);
      pinOverride = { pin: updated.hostKey ?? null, base: liveForward };
      confirmForget = false;
      pushToast("Host key forgotten", { tone: "success" });
      await tick();
      hkSection?.focus(); // the button that had focus is gone
    } catch (err) {
      pushToast(`Couldn't forget the host key: ${String(err)}`, {
        tone: "error",
      });
    } finally {
      forgetting = false;
    }
  }

  function onForgetKeydown(e: KeyboardEvent): void {
    // Esc backs out of the inline confirm only — not the whole form.
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      void cancelForget();
    }
  }

  const groupOptions = $derived([
    { value: "", label: "Ungrouped" },
    ...$groups.map((g) => ({ value: g.id, label: g.name })),
  ]);

  // Existing tags across all tunnels, for type-to-create autocomplete.
  const tagSuggestions = $derived(
    [...new Set($forwards.flatMap((f) => f.tags))]
      .filter((t) => !tags.some((x) => x.toLowerCase() === t.toLowerCase()))
      .sort((a, b) => a.localeCompare(b)),
  );

  function addTag(raw: string): void {
    const t = raw.trim();
    if (t === "") return;
    if (!tags.some((x) => x.toLowerCase() === t.toLowerCase())) {
      tags = [...tags, t];
    }
    tagDraft = "";
  }

  function removeTag(tag: string): void {
    tags = tags.filter((t) => t !== tag);
  }

  function onTagKeydown(e: KeyboardEvent): void {
    if (e.key === "Enter" || e.key === ",") {
      e.preventDefault();
      addTag(tagDraft);
    } else if (e.key === "Backspace" && tagDraft === "" && tags.length > 0) {
      e.preventDefault();
      tags = tags.slice(0, -1);
    }
  }

  const num = (s: string): number => (s.trim() === "" ? NaN : Number(s));

  const values = $derived<ForwardFormValues>({
    name,
    sshHost,
    sshPort: num(sshPort),
    sshUsername,
    localBindAddress,
    localPort: num(localPort),
    remoteHost,
    remotePort: num(remotePort),
    keepAliveIntervalSec: num(keepAliveIntervalSec),
    keepAliveMaxCount: num(keepAliveMaxCount),
    identityFilePath: authMode === "identity" ? identityFilePath || null : null,
    password: authMode === "password" ? password : "",
    hasStoredPassword: authMode === "password" ? hadStoredPassword : false,
    passwordVariable: authMode === "variable" ? passwordVariable : null,
    startTailscaleServe,
    variables: $variables,
  });

  const errors = $derived(validateForwardForm(values));
  const valid = $derived(isFormValid(errors));

  const dirty = $derived(
    name !== (c?.name ?? "") ||
      sshHost !== (c?.sshHost ?? "") ||
      sshPort !== String(c?.sshPort ?? 22) ||
      sshUsername !== (c?.sshUsername ?? "") ||
      authMode !== initialAuth ||
      identityFilePath !== (c?.identityFilePath ?? "") ||
      passwordVariable !== (c?.passwordVariable ?? "") ||
      password !== "" ||
      localBindAddress !== (c?.localBindAddress ?? "127.0.0.1") ||
      localPort !== (c ? String(c.localPort) : "") ||
      remoteHost !== (c?.remoteHost ?? "") ||
      remotePort !== (c ? String(c.remotePort) : "") ||
      keepAliveIntervalSec !== String(c?.keepAliveIntervalSec ?? 30) ||
      keepAliveMaxCount !== String(c?.keepAliveMaxCount ?? 5) ||
      groupId !== (c?.groupId ?? null) ||
      startTailscaleServe !== (c?.startTailscaleServe ?? false) ||
      tags.join(" ") !== (c?.tags ?? []).join(" "),
  );

  // Show an error only after the field is touched or a submit was attempted.
  const showErr = (f: ForwardFormField): string | undefined =>
    submitted || touched.has(f) ? errors[f] : undefined;

  function touch(f: ForwardFormField): void {
    touched.add(f);
  }

  const AUTH_ON_ADVANCED: ForwardFormField[] = [
    "keepAliveIntervalSec",
    "keepAliveMaxCount",
  ];

  async function browse(): Promise<void> {
    try {
      const picked = await pickIdentityFile();
      if (picked !== null) {
        identityFilePath = picked;
        touch("auth");
      }
    } catch (err) {
      pushToast(`Could not open file picker: ${String(err)}`, {
        tone: "error",
      });
    }
  }

  function toInput(): ForwardInput {
    return {
      name: name.trim(),
      sshHost: sshHost.trim(),
      sshPort: num(sshPort),
      sshUsername: sshUsername.trim(),
      identityFilePath:
        authMode === "identity" ? identityFilePath.trim() || null : null,
      localBindAddress: localBindAddress.trim(),
      localPort: num(localPort),
      remoteHost: remoteHost.trim(),
      remotePort: num(remotePort),
      keepAliveIntervalSec: num(keepAliveIntervalSec),
      keepAliveMaxCount: num(keepAliveMaxCount),
      groupId,
      tags,
      passwordVariable:
        authMode === "variable" ? passwordVariable.trim() || null : null,
      startTailscaleServe,
    };
  }

  async function applyPassword(id: string): Promise<void> {
    if (authMode === "password") {
      if (password.trim().length > 0) await setForwardPassword(id, password);
    } else if (hadStoredPassword) {
      // Switched away from a stored password → drop it. With a password
      // variable the backend already deleted it; the extra clear is a no-op.
      await clearForwardPassword(id);
    }
  }

  // --- Variables (spec 03 §24) ---

  // "Logs in as …" — the username with today's plain values substituted.
  const resolvedUsername = $derived(resolveUsername(sshUsername, $variables));
  const usernameDescribedBy = $derived(
    resolvedUsername !== null && !errors.sshUsername
      ? "f-user-hint f-user-preview"
      : "f-user-hint",
  );

  /** Put `{{NAME}}` at the caret (or over the selection) in the username. */
  async function insertVariable(varName: string): Promise<void> {
    const el = document.getElementById("f-user") as HTMLInputElement | null;
    const token = variableToken(varName);
    const start = el?.selectionStart ?? sshUsername.length;
    const end = el?.selectionEnd ?? start;
    sshUsername = sshUsername.slice(0, start) + token + sshUsername.slice(end);
    touch("sshUsername");
    await tick();
    if (el) {
      el.focus();
      const caret = start + token.length;
      el.setSelectionRange(caret, caret);
    }
  }

  const selectedSecret = $derived(
    $secretVariables.find((v) => v.name === passwordVariable),
  );
  const secretOptions = $derived([
    { value: "", label: "Choose a secret variable…" },
    ...$secretVariables.map((v) => ({
      value: v.name,
      label: v.hasStoredValue ? v.name : `${v.name} — no value yet`,
    })),
    // Keep a saved choice visible even if it is no longer a secret variable,
    // so the select doesn't silently show something else (validation flags it).
    ...(passwordVariable !== "" && !selectedSecret
      ? [{ value: passwordVariable, label: `${passwordVariable} — not found` }]
      : []),
  ]);

  // Web UI (spec 03 §24): whenever this save would start sending a secret
  // variable somewhere new — a new tunnel, a different variable, another
  // server, or a server it is no longer allowed on — its value is typed once.
  // Mirrors the backend's rule; the desktop app never asks.
  let variableProof = $state("");
  let proofError = $state<string | null>(null);
  const proofEndpoint = $derived(
    endpointKey(sshHost, Number.parseInt(sshPort, 10) || 22),
  );
  const needsProof = $derived(
    isWeb &&
      authMode === "variable" &&
      !!selectedSecret &&
      selectedSecret.hasStoredValue &&
      !(
        // Same variable on the very same server (compared as typed, like
        // the backend's pin rule), still allowed there and already pinned.
        c !== undefined &&
        c.passwordVariable === passwordVariable &&
        c.sshHost === sshHost.trim() &&
        String(c.sshPort) === sshPort.trim() &&
        c.hostKey !== null &&
        selectedSecret.allowedEndpoints.includes(proofEndpoint)
      ),
  );
  // Forgetting the pin of a tunnel that sends a secret variable lets the next
  // connection trust any server; over the web that needs the desktop app or
  // the CLI (the backend refuses it without a proof).
  const forgetBlocked = $derived(isWeb && !!c?.passwordVariable);

  async function save(): Promise<void> {
    submitted = true;
    proofError =
      needsProof && variableProof === ""
        ? `Enter the value of ${passwordVariable} to allow it on ${proofEndpoint}.`
        : null;
    if (!valid || proofError) {
      // Errors on the Advanced tab shouldn't hide behind General.
      if (AUTH_ON_ADVANCED.some((f) => errors[f])) tab = "advanced";
      shake = true;
      setTimeout(() => (shake = false), 220);
      focusFirstError();
      return;
    }
    saving = true;
    let result: ForwardConfig;
    try {
      const input = toInput();
      if (needsProof) {
        try {
          await allowVariableEndpoint({
            name: input.passwordVariable ?? "",
            sshHost: input.sshHost,
            sshPort: input.sshPort,
            value: variableProof,
          });
        } finally {
          variableProof = "";
        }
      }
      result =
        mode === "add"
          ? await createForward(input)
          : await updateForward(c!.id, input);
    } catch (err) {
      pushToast(`Save failed: ${String(err)}`, { tone: "error" });
      saving = false;
      return;
    }
    // The config is now persisted. A failure applying the password is a
    // SEPARATE, softer failure — the tunnel exists, it just has no stored
    // secret (F47: don't report "Save failed" when the config saved fine).
    try {
      await applyPassword(result.id);
    } catch (err) {
      pushToast(
        `Tunnel ${mode === "add" ? "created" : "saved"}, but the password wasn't stored: ${String(err)}`,
        { tone: "error" },
      );
      onSaved?.();
      onClose();
      return;
    }
    pushToast(mode === "add" ? "Tunnel added" : "Changes saved", {
      tone: "success",
    });
    onSaved?.();
    onClose();
  }

  function focusFirstError(): void {
    queueMicrotask(() => {
      const first = document.querySelector<HTMLElement>(
        ".form [aria-invalid='true']",
      );
      first?.focus();
    });
  }

  function requestClose(): void {
    if (dirty && !saving) confirmDiscard = true;
    else onClose();
  }

  function onKeydown(e: KeyboardEvent): void {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      void save();
    }
  }
</script>

<!-- ⌘↵ saves from anywhere in the (modal) form (spec §7 keyboard). -->
<svelte:window onkeydown={onKeydown} />

<Dialog
  title={mode === "add" ? "Add tunnel" : "Edit tunnel"}
  onClose={requestClose}
>
  <form
    class="form"
    class:shake
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    <SegmentedControl
      value={tab}
      ariaLabel="Form sections"
      options={[
        { value: "general", label: "General" },
        { value: "advanced", label: "Advanced" },
      ]}
      onchange={(v) => (tab = v as Tab)}
    />

    <!-- Both panels stay mounted; we hide the inactive one so state is kept. -->
    <div class="panel" hidden={tab !== "general"}>
      <div class="row">
        <label class="lbl" for="f-name">Name</label>
        <Input
          id="f-name"
          bind:value={name}
          placeholder="e.g. Production DB"
          invalid={!!showErr("name")}
          errorText={showErr("name")}
          onkeydown={() => touch("name")}
        />
      </div>

      <p class="overline group-head">Group &amp; tags</p>
      <div class="row">
        <label class="lbl" for="f-group">Group</label>
        <div class="group-select">
          <Select
            id="f-group"
            ariaLabel="Group"
            value={groupId ?? ""}
            options={groupOptions}
            onchange={(v) => (groupId = v === "" ? null : v)}
          />
        </div>
      </div>
      <div class="row">
        <label class="lbl" for="f-tags">Tags</label>
        <div class="tag-input" role="group" aria-label="Tags">
          {#each tags as tag (tag)}
            <TagPill label={tag} removable onRemove={() => removeTag(tag)} />
          {/each}
          <input
            id="f-tags"
            class="tag-draft"
            type="text"
            list="tag-suggestions"
            placeholder={tags.length === 0 ? "Add a tag…" : "Add…"}
            autocomplete="off"
            bind:value={tagDraft}
            onkeydown={onTagKeydown}
            onblur={() => addTag(tagDraft)}
          />
          <datalist id="tag-suggestions">
            {#each tagSuggestions as s (s)}
              <option value={s}></option>
            {/each}
          </datalist>
        </div>
        <p class="hint">
          Press Enter or comma to add. Free-form (e.g. db, api).
        </p>
      </div>

      <p class="overline group-head">SSH server</p>
      <div class="row">
        <label class="lbl" for="f-host">Host</label>
        <Input
          id="f-host"
          bind:value={sshHost}
          placeholder="bastion.example.com"
          mono
          invalid={!!showErr("sshHost")}
          errorText={showErr("sshHost")}
          onkeydown={() => touch("sshHost")}
        />
      </div>
      <div class="grid-2">
        <div class="row">
          <label class="lbl" for="f-port">Port</label>
          <Input
            id="f-port"
            type="number"
            inputmode="numeric"
            min={1}
            max={65535}
            bind:value={sshPort}
            placeholder="22"
            mono
            invalid={!!showErr("sshPort")}
            errorText={showErr("sshPort")}
            onkeydown={() => touch("sshPort")}
          />
        </div>
        <div class="row">
          <label class="lbl" for="f-user">Username</label>
          <Input
            id="f-user"
            bind:value={sshUsername}
            placeholder="deploy"
            mono
            autocomplete="off"
            describedby={usernameDescribedBy}
            invalid={!!showErr("sshUsername")}
            errorText={showErr("sshUsername")}
            onkeydown={() => touch("sshUsername")}
          />
          {#if resolvedUsername !== null && !errors.sshUsername}
            <p class="hint resolved" id="f-user-preview">
              Logs in as <span class="mono selectable">{resolvedUsername}</span>
            </p>
          {/if}
          <div class="var-insert">
            <p class="hint" id="f-user-hint">
              {#if $plainVariables.length > 0}
                <span class="mono tok">{variableToken("NAME")}</span> inserts a variable:
              {:else}
                <span class="mono tok">{variableToken("NAME")}</span> inserts a plain
                variable from Settings → Variables.
              {/if}
            </p>
            {#each $plainVariables as v (v.name)}
              <button
                type="button"
                class="var-chip mono"
                aria-label="Insert {variableToken(v.name)} into the username"
                title={v.value}
                onclick={() => void insertVariable(v.name)}
              >
                {variableToken(v.name)}
              </button>
            {/each}
          </div>
        </div>
      </div>

      {#if mode === "edit" && c}
        <p class="overline group-head" id="f-hostkey-head">Host key</p>
        <div
          class="row hostkey"
          role="group"
          aria-labelledby="f-hostkey-head"
          tabindex="-1"
          bind:this={hkSection}
        >
          {#if pin}
            <dl class="hk-dl">
              <HostKeyFingerprint
                label="Fingerprint"
                {pin}
                copyLabel="Copy the pinned fingerprint for {c.name}"
              />
            </dl>
            {#if confirmForget}
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <div class="hk-confirm" onkeydown={onForgetKeydown}>
                <p class="hk-confirm-text" id="f-forget-q">
                  Forget this key? The next connection pins whatever key the
                  server presents, so only do this when you know the server's
                  key changed.
                </p>
                <div class="hk-confirm-actions">
                  <button
                    bind:this={keepKeyBtn}
                    type="button"
                    class="btn-quiet"
                    onclick={() => void cancelForget()}
                  >
                    Keep key
                  </button>
                  <Button
                    size="sm"
                    variant="danger"
                    loading={forgetting}
                    ariaLabel="Forget host key for {c.name}"
                    onclick={() => void forget()}
                  >
                    Forget key
                  </Button>
                </div>
              </div>
            {:else}
              <div class="hk-meta">
                <span class="hint">
                  {#if pin.pinnedAt}
                    Pinned on <time datetime={pin.pinnedAt}
                      >{formatPinnedAt(pin.pinnedAt)}</time
                    >
                  {:else}
                    Pinned
                  {/if}
                </span>
                {#if !forgetBlocked}
                  <span bind:this={forgetBtnWrap}>
                    <Button
                      size="sm"
                      ariaLabel="Forget pinned host key for {c.name}"
                      onclick={() => void openForget()}
                    >
                      Forget…
                    </Button>
                  </span>
                {/if}
              </div>
            {/if}
          {:else}
            <p class="hint hk-empty">
              Not pinned yet — pinned on the first successful connection.
            </p>
          {/if}
          {#if pin && forgetBlocked}
            <p class="hint">
              This tunnel sends a secret variable, so its pin can only be
              forgotten from the desktop app or the CLI.
            </p>
          {/if}
          {#if pin && serverChanged}
            <p class="hint warn">
              You changed the host or port, so saving clears this pin.
            </p>
          {:else}
            <p class="hint">Changing the SSH host or port clears the pin.</p>
          {/if}
        </div>
      {/if}

      <p class="overline group-head">Authentication</p>
      <SegmentedControl
        value={authMode}
        ariaLabel="Authentication method"
        options={[
          { value: "password", label: "Password" },
          { value: "identity", label: "Identity file" },
          { value: "variable", label: "Variable" },
        ]}
        onchange={(v) => {
          authMode = v as Auth;
          // Variable mode starts with no choice; flag that only once the user
          // picks from the list or tries to save, not on the switch itself.
          if (v !== "variable") touch("auth");
        }}
      />
      {#if authMode === "variable"}
        <div class="row">
          {#if $secretVariables.length === 0 && passwordVariable === ""}
            <span class="lbl">Password variable</span>
            <p class="hint var-empty">
              No secret variables yet. Add one in Settings → Variables, then
              choose it here — every tunnel that uses it shares one password.
            </p>
          {:else}
            <label class="lbl" for="f-pwvar">Password variable</label>
            <div class="group-select">
              <Select
                id="f-pwvar"
                value={passwordVariable}
                options={secretOptions}
                onchange={(v) => {
                  passwordVariable = v;
                  touch("auth");
                }}
              />
            </div>
            {#if needsProof}
              <label class="lbl" for="f-pwvar-proof"
                >Confirm {passwordVariable} for this server</label
              >
              <Input
                id="f-pwvar-proof"
                type="password"
                bind:value={variableProof}
                placeholder="Value of {passwordVariable}"
                autocomplete="off"
                describedby="f-pwvar-proof-hint"
                invalid={!!proofError}
                errorText={proofError ?? undefined}
              />
              <p class="hint" id="f-pwvar-proof-hint">
                From the web UI, a secret variable starts going to a server only
                after you type its value. This allows
                <span class="mono">{proofEndpoint}</span>.
              </p>
            {/if}
            {#if selectedSecret && !selectedSecret.hasStoredValue}
              <p class="hint warn">
                {selectedSecret.name} has no value yet. Set it in Settings → Variables
                before connecting.
              </p>
            {:else}
              <p class="hint">
                Takes the password from a secret variable, so changing the
                variable updates every tunnel that uses it.
              </p>
            {/if}
          {/if}
          {#if hadStoredPassword}
            <p class="hint">
              Saving deletes the password stored for this tunnel itself.
            </p>
          {/if}
        </div>
      {:else if authMode === "identity"}
        <div class="row">
          <label class="lbl" for="f-identity">Identity file</label>
          {#if isWeb}
            <!-- Web mode: the key must exist on the server running the
                 tunnels, which a browser file picker cannot reach. -->
            <Input
              id="f-identity"
              bind:value={identityFilePath}
              placeholder="~/.ssh/id_ed25519"
              describedby="f-identity-hint"
              autocomplete="off"
              mono
            />
            <p class="hint" id="f-identity-hint">
              Path to the private key on the server running Agent Portal, not on
              this computer.
            </p>
          {:else}
            <div class="browse">
              <Input
                id="f-identity"
                bind:value={identityFilePath}
                placeholder="~/.ssh/id_ed25519"
                mono
              />
              <Button onclick={() => void browse()}>Browse…</Button>
            </div>
          {/if}
        </div>
      {:else}
        <div class="row">
          <label class="lbl" for="f-password">Password</label>
          <Input
            id="f-password"
            type="password"
            bind:value={password}
            placeholder={hadStoredPassword
              ? "•••••••• (stored — leave blank to keep)"
              : "Enter password"}
          />
          {#if $keychainUnavailable}
            <p class="hint warn">
              {#if isWeb}
                No keychain on the server — passwords are stored there in a
                plaintext fallback file.
              {:else}
                OS keychain unavailable — passwords are stored in a local
                plaintext fallback file.
              {/if}
            </p>
          {/if}
        </div>
      {/if}
      {#if showErr("auth")}
        <p class="hint err">{showErr("auth")}</p>
      {/if}

      <p class="overline group-head">Port forwarding</p>
      <div class="forwarding">
        <div class="fwd-col">
          <span class="overline sub">Local</span>
          <div class="fwd-pair">
            <Input
              ariaLabel="Local bind address"
              bind:value={localBindAddress}
              placeholder="127.0.0.1"
              mono
              invalid={!!showErr("localBindAddress")}
              errorText={showErr("localBindAddress")}
              onkeydown={() => touch("localBindAddress")}
            />
            <Input
              ariaLabel="Local port"
              type="number"
              inputmode="numeric"
              min={1}
              max={65535}
              bind:value={localPort}
              placeholder="5432"
              mono
              invalid={!!showErr("localPort")}
              errorText={showErr("localPort")}
              onkeydown={() => touch("localPort")}
            />
          </div>
        </div>
        <span class="arrow mono" aria-hidden="true">→</span>
        <div class="fwd-col">
          <span class="overline sub">Remote</span>
          <div class="fwd-pair">
            <Input
              ariaLabel="Remote host"
              bind:value={remoteHost}
              placeholder="10.0.4.12"
              mono
              invalid={!!showErr("remoteHost")}
              errorText={showErr("remoteHost")}
              onkeydown={() => touch("remoteHost")}
            />
            <Input
              ariaLabel="Remote port"
              type="number"
              inputmode="numeric"
              min={1}
              max={65535}
              bind:value={remotePort}
              placeholder="5432"
              mono
              invalid={!!showErr("remotePort")}
              errorText={showErr("remotePort")}
              onkeydown={() => touch("remotePort")}
            />
          </div>
        </div>
      </div>
    </div>

    <div class="panel" hidden={tab !== "advanced"}>
      <p class="overline group-head">Keep-alive</p>
      <div class="row">
        <label class="lbl" for="f-ka-interval">Interval (seconds)</label>
        <Input
          id="f-ka-interval"
          type="number"
          inputmode="numeric"
          min={0}
          bind:value={keepAliveIntervalSec}
          placeholder="30"
          mono
          invalid={!!showErr("keepAliveIntervalSec")}
          errorText={showErr("keepAliveIntervalSec")}
          onkeydown={() => touch("keepAliveIntervalSec")}
        />
        <p class="hint">How often to send a keep-alive. 0 uses the default.</p>
      </div>
      <div class="row">
        <label class="lbl" for="f-ka-max">Max unanswered</label>
        <Input
          id="f-ka-max"
          type="number"
          inputmode="numeric"
          min={0}
          bind:value={keepAliveMaxCount}
          placeholder="5"
          mono
          invalid={!!showErr("keepAliveMaxCount")}
          errorText={showErr("keepAliveMaxCount")}
          onkeydown={() => touch("keepAliveMaxCount")}
        />
        <p class="hint">Drop the tunnel after this many missed keep-alives.</p>
      </div>

      <p class="overline group-head">Tailscale Serve</p>
      <div class="row">
        <div class="toggle-row">
          <Toggle
            checked={startTailscaleServe}
            ariaLabel="Start Tailscale Serve on connect"
            onchange={(v) => (startTailscaleServe = v)}
          />
          <span class="lbl">Start Tailscale Serve on connect</span>
        </div>
        <p class="hint">
          On tunnel start, Portal checks <span class="mono"
            >tailscale serve</span
          >
          on the host and starts it if needed (https://&lt;host&gt;.ts.net:&lt;remotePort&gt;
          → 127.0.0.1:&lt;remotePort&gt;, so several agents can share one host). An
          already-running serve is left untouched, and disconnecting does not stop
          it — useful for reaching this agent from the Android app without SSH credentials
          on the phone.
        </p>
      </div>
    </div>

    <!-- Submit lives in the footer; this hidden button lets Enter submit. -->
    <button type="submit" class="sr-submit" tabindex="-1" aria-hidden="true"
    ></button>
  </form>

  {#snippet footer()}
    {#if confirmDiscard}
      <span class="discard-note">Discard unsaved changes?</span>
      <Button onclick={() => (confirmDiscard = false)}>Keep editing</Button>
      <Button variant="danger" onclick={onClose}>Discard</Button>
    {:else}
      <Button onclick={requestClose}>Cancel</Button>
      <Button
        variant="primary"
        loading={saving}
        disabled={!valid || (mode === "edit" && !dirty)}
        onclick={() => void save()}
      >
        {mode === "add" ? "Save tunnel" : "Save changes"}
      </Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
    padding-bottom: var(--sp-2);
  }
  .panel {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
  }
  .panel[hidden] {
    display: none;
  }
  .row {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    min-width: 0;
  }
  .lbl {
    font-size: var(--fs-body);
    font-weight: 500;
    color: var(--text);
  }
  .toggle-row {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
  }
  .grid-2 {
    display: grid;
    grid-template-columns: 1fr 1.6fr;
    gap: var(--sp-4);
  }
  .group-head {
    margin: var(--sp-3) 0 0;
  }
  .group-select {
    display: flex;
  }
  .group-select :global(.select),
  .group-select :global(select) {
    width: 100%;
  }
  .tag-input {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-2);
    min-height: var(--input-h);
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--radius-sm);
    border: var(--border-w) solid var(--border);
    background: var(--surface);
  }
  :global([data-theme="dark"]) .tag-input {
    background: var(--surface-2);
  }
  .tag-input:focus-within {
    border-width: var(--border-w-emph);
    border-color: var(--accent);
    box-shadow: 0 0 0 3px var(--focus-ring-halo);
  }
  .tag-draft {
    flex: 1;
    min-width: 80px;
    border: none;
    background: transparent;
    color: var(--text);
    font-size: var(--fs-body);
  }
  .tag-draft:focus {
    outline: none;
  }
  .tag-draft::placeholder {
    color: var(--text-3);
  }
  .browse {
    display: flex;
    gap: var(--sp-3);
    align-items: flex-start;
  }
  .browse :global(.field) {
    flex: 1;
  }
  .forwarding {
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: end;
    gap: var(--sp-3);
  }
  .fwd-col {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    min-width: 0;
  }
  .sub {
    color: var(--text-3);
  }
  .fwd-pair {
    display: grid;
    grid-template-columns: 1.4fr 1fr;
    gap: var(--sp-2);
  }
  .arrow {
    padding-bottom: var(--sp-3);
    color: var(--text-2);
    font-size: var(--fs-title-md);
  }
  .hint {
    margin: 0;
    font-size: var(--fs-body-sm);
    line-height: var(--lh-body-sm);
    color: var(--text-2);
  }
  .hint.err {
    color: var(--status-error-fg);
  }
  .hint.warn {
    color: var(--status-pending-fg);
  }
  /* Username variables: the resolved login and the insert chips. */
  .resolved {
    color: var(--text-2);
    overflow-wrap: anywhere;
  }
  .resolved .mono {
    font-size: var(--fs-mono-sm);
    color: var(--text);
  }
  .tok {
    font-size: var(--fs-mono-sm);
    color: var(--text);
  }
  .var-insert {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-2);
    min-width: 0;
  }
  .var-chip {
    max-width: 100%;
    min-height: var(--btn-h-sm);
    padding: 0 var(--sp-2);
    border: var(--border-w) solid var(--border);
    border-radius: var(--radius-xs);
    background: var(--surface-2);
    color: var(--text);
    font-size: var(--fs-mono-sm);
    line-height: var(--lh-mono-sm);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    cursor: pointer;
    transition:
      background-color var(--dur-fast) var(--ease-standard),
      border-color var(--dur-fast) var(--ease-standard);
  }
  .var-chip:hover {
    background: var(--accent-subtle);
    border-color: var(--border-strong);
  }
  .var-chip:active {
    background: var(--accent-subtle-2);
  }
  .var-empty {
    padding: var(--sp-3);
    border: var(--border-w) dashed var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--text);
  }
  .hostkey:focus {
    outline: none;
  }
  .hostkey:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: 2px;
  }
  .hk-dl {
    margin: 0;
  }
  .hk-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-2);
  }
  .hk-empty {
    color: var(--text);
  }
  .hk-confirm {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    padding: var(--sp-3);
    border: var(--border-w) solid var(--border-strong);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
  }
  .hk-confirm-text {
    margin: 0;
    font-size: var(--fs-body-sm);
    line-height: var(--lh-body-sm);
    color: var(--text);
  }
  .hk-confirm-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--sp-2);
  }
  /* Secondary-sm look for the safe choice, kept as a raw button so it can
     take initial focus (Button does not forward a ref). */
  .btn-quiet {
    height: var(--btn-h-sm);
    padding: 0 var(--sp-3);
    border-radius: var(--radius-sm);
    border: var(--border-w) solid var(--border);
    background: var(--surface);
    color: var(--text);
    font-size: var(--fs-body-sm);
    font-weight: 500;
    cursor: pointer;
    transition: background-color var(--dur-fast) var(--ease-standard);
  }
  .btn-quiet:hover {
    background: var(--hover);
    border-color: var(--border-strong);
  }
  .btn-quiet:active {
    background: var(--active);
  }
  .discard-note {
    margin-right: auto;
    font-size: var(--fs-body-sm);
    color: var(--text-2);
  }
  .sr-submit {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0, 0, 0, 0);
    border: 0;
    padding: 0;
  }
  .shake {
    animation: shake var(--dur-fast) var(--ease-standard) 0s 2;
  }
  @keyframes shake {
    0%,
    100% {
      transform: translateX(0);
    }
    25% {
      transform: translateX(-4px);
    }
    75% {
      transform: translateX(4px);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .shake {
      animation: none;
    }
  }
</style>
