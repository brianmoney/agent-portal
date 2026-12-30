# Agent Portal — MVP plan

Status: agreed direction (2026-12-19). Desktop first; native Android app later.
Base: fork of [kalfian/tunnel-pilot](https://github.com/kalfian/tunnel-pilot) (v2.5.0, MIT).

## 1. Goal

One desktop app that lists all of my HTTP-reachable AI agents (DSH, OpenCode, generic
web agents), brings up the SSH tunnel each one needs on demand, and shows the selected
agent in an in-app web canvas.

- Agents may be reachable directly (`http://<tailnet-host>:<port>`) or only on the
  remote host's loopback (`127.0.0.1:<port>`), which needs a tunnel-pilot forward.
- Desktop (Windows) is the only target for the MVP.
- Android is a future native app that reuses the Rust core; it is **not** a browser
  portal, and the desktop app must not grow a web server for it.

## 2. What the base already gives us

- `tunnel-pilot` desktop app: Rust/tokio SSH engine (`russh`) with per-forward supervisor,
  auto-reconnect, keep-alive, host-key pinning, groups/tags, tray, persistent JSON config,
  keychain credentials, Svelte 5 UI.
- Layering to build on: `src-tauri/src/ops/` holds Tauri-free service functions used by
  Tauri commands, tray, CLI socket and the web dispatcher. New agent logic goes there,
  never in commands or components.
- `tunnel-pilot-cli` (headless server + web UI) is Unix-only (Unix socket, unix signals,
  systemd/launchd) and is **out of scope**; do not port it to Windows for this product.
- Updater endpoint in this fork points at `brianmoney/agent-portal` releases (none yet)
  so the app can never auto-update itself into upstream Tunnel Pilot. The upstream
  minisign public key is still in `tauri.conf.json`; generate a fork-owned key pair before
  publishing signed releases.

## 3. Hard-won constraints

1. **No iframes for agent UIs.** DSH requires a per-process launch token
   (`http://127.0.0.1:<port>/?token=...`) and binds its session to the exact `host:port`
   authority. OpenCode signs in through a one-time `opencode pair` link
   (`/auth/connect/<code>`, 5-minute expiry) and sets a long-lived session cookie.
   Both are separate origins; embedding them in the portal page would be cross-site,
   trip frame-blocking headers and `SameSite` cookie rules, and force us to weaken the
   portal's CSP. The canvas must be a **native webview** loading the agent URL directly.
2. **Stable local ports.** Cookies and DSH authority binding are origin-scoped. Each
   tunneled agent pins its local port (simplest: mirror the remote port, e.g.
   `127.0.0.1:43080 -> remote 127.0.0.1:43080`) and always uses `127.0.0.1`, never
   `localhost`. Changing the local port means signing in again.
3. **tunnel-pilot speaks plain SSH.** A target host that only accepts `tailscale ssh`
   is not a valid forward target without an sshd or an intermediary hop.
4. **Sessions are the agent's own.** The portal never stores agent passwords/tokens in
   config. Sign-in links are pasted at runtime (or kept in memory); the WebView profile
   remembers cookies across app restarts. DSH's per-process token likely dies with the
   agent process; verify in the spike and design the re-sign-in path around that.
5. **Secrets rules unchanged** from `CLAUDE.md` / `spec/AGENTS.md`: no secrets in config,
   logs, IPC events or backups. Agent sign-in links are secrets.

## 4. Product shape

Add an **Agents** section to the existing desktop app and make it the landing view.

### 4.1 Agent record (JSON config, `agents` array)

```jsonc
{
  "id": "kf-dsh",
  "name": "DSH — knowledge-forge",
  "kind": "dsh",                    // dsh | opencode | web
  "forwardId": "<forward id>" | null, // null = direct URL, no tunnel
  "url": "http://127.0.0.1:43080",  // local URL after the forward is up
  "healthPath": "/"
}
```

- Loaded with `#[serde(default)]` so existing tunnel-pilot configs keep working; the
  config store's atomic read-modify-write is reused.
- A forward can be turned into an agent shortcut in one click ("Create agent from
  forward"); the local URL is pre-filled from the forward's local bind/port.
- Validation in `ops/agents.rs`: unique id/name, `http`/`https` URL, URL host must be
  `127.0.0.1`, `localhost` is normalised/rejected, forward must exist when `forwardId` is
  set, `kind` in the closed set.

### 4.2 Launch orchestration (`ops/agents.rs`)

`prepare_agent(id)`:

1. If `forwardId` is set: connect it and wait for `connected`/`error` (reuse the CLI's
   wait-for-terminal logic), bounded timeout (~15 s).
2. Probe `GET <url><healthPath>` until any HTTP response or timeout:
   - 2xx/3xx -> `ready`
   - 401/403 -> `needsSignIn` (reachable, agent wants a session)
   - refused/timeout -> `unreachable` with reason
3. Return `{ agentId, url, tunnelStatus, agentStatus, httpStatus }`.

Errors stay distinct per stage: tunnel auth/host-key/bind errors, agent unreachable,
port busy. No retries hidden from the user beyond the tunnel's own reconnect policy.

### 4.3 Agents UI

- Launcher cards: name, kind, local URL, tunnel state, reachability, last used.
- Add/Edit dialog: the fields from 4.1, forward picker, "open in browser" default off.
- Clicking an agent runs `prepare_agent`; the card shows `connecting tunnel…`,
  `waiting for agent…`, `ready`, `sign-in needed`, or the specific error.
- Empty state points at Connections and "Create agent from forward".

### 4.4 Canvas

- Tab strip in the Svelte shell (one tab per open agent, status dot, reload, "open in
  browser", close). Canvas host contract in the frontend:
  `open(agentId, url) / reload / close / setBounds` — desktop implementation now, Android
  WebView later.
- Desktop implementation: Tauri v2 native child webview (WebView2 on Windows) positioned
  in a reserved pane below the tab strip. Fallback if multiwebview is not workable on
  Windows: one `WebviewWindow` per agent. "Open in browser" always remains available.
- Inactive agents can be destroyed to save memory; cookies persist in the WebView profile.
- **Sign-in flow:** on `needsSignIn`, the canvas shows a sheet asking for the agent's
  launch/pair URL (DSH: `dsh web: …?token=…`; OpenCode: `opencode pair` link). The URL is
  loaded once in the same webview, never logged or persisted by default. If an agent
  process restarts and the session dies, the sheet returns.
- URLs opened by the canvas are restricted to configured agent URLs (plus the pasted
  sign-in link for that origin) — no arbitrary navigation from agent content.

## 5. MVP scope

In:

- Agent config model + CRUD ops/commands + TS types/ipc wrappers + tests.
- Agents launcher view (landing), add/edit/delete, create-from-forward.
- On-demand tunnel connect + health probe + distinct status/error states.
- Canvas with native webview tabs (or WebviewWindow fallback), sign-in sheet,
  open-in-browser, reload/close.
- Existing Connections/Logs/Settings, tray, configs, and tunnel engine unchanged.

Out:

- Any browser/remote portal, Windows port of `tunnel-pilot-cli`, Android build.
- Auto-discovering agents, starting/stopping agent processes on hosts, fetching DSH
  tokens from remote logs automatically.
- Multi-user roles, terminal streaming, traffic inspection, agent-to-agent routing.

## 6. Milestones

| # | Work | Done when |
|---|------|-----------|
| 0 | Spike: build/run fork on Windows; hardcoded agent URL in Tauri child webview; verify DSH token sign-in + OpenCode pair sign-in; cookie persistence across app restart; decide child webview vs WebviewWindow | **Done 2026-12-20** — child webview; dummy-agent cookie sign-in and persistence verified interactively by the owner |
| 1 | Launcher + tunnel orchestration (`ops/agents.rs`, commands, types, Agents view, create-from-forward); "Open" in system browser first | **Built 2026-12-20; first interactive run done** (agent added and loaded via pasted launch URL; pairing flow and stuck sign-in hint fixed). One click brings a tunnel up and opens a configured agent in the browser; forward-backed launch still to be exercised. |
| 2 | Canvas: tabbed native webviews, status strip, sign-in sheet, open-in-browser, error states | Two agents open in tabs, switch in one click, sessions survive switching and restart |
| 3 | Harden: validation + Rust/TS tests, docs, palette entries, attribution/licence | `pnpm check`, `pnpm test`, `cargo test`, `cargo clippy -D warnings` green |

## 7. MVP acceptance

- With all tunnels down and the app freshly started, clicking a tunneled agent connects
  its tunnel and shows the agent UI in the canvas; opening a second agent leaves the
  first signed in.
- A direct URL agent opens without touching any tunnel.
- Tunnel failure, agent unreachable, port conflict, and 401 each show a distinct,
  actionable state.
- Retrying after an agent restart offers the sign-in sheet again instead of a blank or
  silently broken canvas.
- Existing tunnel features and config remain intact.

## 8. Spike results (2026-12-19)

Implemented and compiled:

- `src-tauri/src/canvas/mod.rs` — spike canvas host: Tauri child webview
  (`Window::add_child`, requires the `unstable` Cargo feature on `tauri`), loopback-only
  URL validation, `canvas_open` / `canvas_set_bounds` / `canvas_navigate` /
  `canvas_close` commands; `on_page_load` and `on_navigation` hooks log page loads and
  block non-loopback navigation.
- `src-tauri/capabilities/default.json` now scopes the capability to `webviews: ["main"]`
  instead of `windows: ["main"]`, so the agent child webview gets no portal IPC access.
- `src/lib/canvas.ts` — `CanvasHost` interface (open / setBounds / navigate / close),
  desktop implementation over the commands, `null` in web mode. This is the seam the
  future Android WebView host implements.
- `src/lib/routes/AgentsView.svelte` — spike Agents view (landing tab, `⌘1`):
  manual loopback URL field, Open/Reload/Close, bounds tracking with `ResizeObserver`.
- `src/lib/ui/view.ts`, `App.svelte`, `CommandPalette.svelte` — Agents added as the
  landing view; Connections `⌘2`, Activity `⌘3`, Settings `⌘4` / `⌘,`.
- `src/lib/ipc.ts`, `src/lib/types.ts` — `CanvasBounds` + typed command wrappers.

Verified in this session:

- `pnpm check`, `pnpm test`, `pnpm lint`, `pnpm build`, `cargo check` green.
- `cargo test` currently fails in this environment before running any test:
  the test harness exits `0xc0000139` (STATUS_ENTRYPOINT_NOT_FOUND). Not diagnosed yet;
  does not affect `cargo check`/`pnpm tauri dev`. Re-check before hardening.

**Not yet verified — interactive UI run.** Tool-launched processes on this machine run
on a non-interactive window station (`W\D`), so the app window created by a shell here
is never shown on the user's desktop and WebView2 does not instantiate for it. Launching
via a scheduled task / `explorer.exe` did not change that. The child-webview canvas,
DSH/OpenCode sign-in and cookie persistence across restart therefore still need one
manual interactive run.

### M1 launcher built (2026-12-20)

- **Backend**:
  - `state/models.rs`: `AgentKind` (`dsh`/`opencode`/`web`), `AgentConfig`,
    `AgentInput`, `AgentStatus` (`ready`/`needsSignIn`/`unreachable`), `AgentLaunch`;
    `AppSnapshot.agents`.
  - `storage/config_file.rs`: `ConfigDocument.agents` with `#[serde(default)]`,
    `save_agents` (read-merge-write); v1 migration writes an empty list.
  - `state/mod.rs`: `agents` mirror in `AppState`, `agents_lock`, `agents_snapshot`/
    `get_agent`/`upsert_agent`/`remove_agent`, `agents://changed` event,
    `persist_agents`.
  - `ops/agents.rs` (Tauri-free): URL validation/normalisation (scheme defaults to
    `http://`, `localhost` → `127.0.0.1`, host must be `127.0.0.1`, explicit port,
    no credentials/query/fragment), unique case-insensitive name, health-path
    validation, forward port/bind check; CRUD; `prepare` = connect/retry the forward
    if any, wait up to 15 s for `connected`/`error`, then `GET <origin><healthPath>`
    (5 s timeout) and map 2xx/3xx → ready, 401/403 → needsSignIn, else unreachable.
    Unit tests live in the module (not run: `cargo test` still exits `0xc0000139` on
    this machine).
  - `commands/agents.rs`: `list_agents`, `create_agent`, `update_agent`,
    `delete_agent`, `prepare_agent`, `open_agent_url`; registered in `lib.rs`.
  - `platform/browser.rs`: "Open" in the OS default browser (`explorer.exe` on
    Windows, `open` on macOS, `xdg-open` on Linux), only after the canvas's
    loopback URL validation.
  - Dependencies added: `reqwest` (`rustls`) for the health probe and `url`.
- **Frontend**:
  - `types.ts`/`ipc.ts`/`events.ts`/`stores/agents.ts`/`hydrate.ts` +
    `hydrate.test.ts`: agent types, command wrappers, `agents://changed`, store and
    snapshot reconciliation.
  - `AgentsView.svelte`: launcher cards (name, kind, tunnel/direct, URL), per-agent
    launch states (preparing / ready / needs-sign-in / unreachable with the stage
    error), "Open in canvas" and "Open" (system browser), edit/delete confirm,
    empty state; canvas bar with runtime URL field for a pasted token / pairing
    link, Reload, Open in browser, Close. With the canvas open the agent's card
    list is replaced by the pane; closing returns to the cards. The yellow
    "sign-in needed" hint clears as soon as a pairing link is loaded from the
    form, or the canvas URL bar is reloaded / opened in the browser (the earlier
    M1 run left it up after the pasted link had already worked). After opening
    with a pairing link the bar shows the saved base URL, not the one-time link.
  - `AgentFormDialog.svelte`: add/edit (name, kind, forward picker with URL
    prefill, base URL, health path), validation errors inline. The URL field also
    accepts a pasted pairing/sign-in link (`agentUrl.ts`): a DSH `?token=…` link
    or an OpenCode `/auth/connect/…` link is split into the saved loopback base
    (its origin) plus a one-time pairing link held only in memory; the button
    becomes **Add & open** / **Save & open** and loads the link once in the
    canvas. The pairing link is never persisted or shown after it is used.
  - `src/lib/agentUrl.ts` + `agentUrl.test.ts`: pure split/normalise helper for pasted
    base URLs and pairing links (localhost → 127.0.0.1, explicit port required,
    non-loopback/credential/non-http rejected).
  - Connections row menu: "Create agent…" prefills a draft from the forward
    (`agentDraft`) and switches to Agents.
- **Security / compatibility**:
  - A token / sign-in link is rejected from the saved URL (query/fragment not
    allowed); only the loopback base URL is stored, logged or emitted. Sign-in
    links are pasted into the canvas bar at runtime.
  - Web transport (`ops/dispatch.rs`) deliberately has no agents commands
    (desktop-only); the future Android app reuses `ops::agents`.
  - Backup export/import still covers only forwards/groups/variables: `agents` do
    not round-trip through backup yet (follow-up, alongside M2/M3).
  - The optional `--no-default-features --features server` build still compiles
    `ops/agents.rs`; `commands`/`platform::browser`/canvas remain `gui`-only.
- **Unique fork identity (2026-12-20).** The owner had to restart the installed
  Tunnel Pilot after a dev run; two possible interference points were still shared,
  and are now unique:
  - **OS process / binary**: Cargo package and desktop binary are `agent-portal`
    (`pnpm tauri dev` runs `target\debug\agent-portal.exe`); the stale
    `target\debug\tunnel-pilot.exe` build artifact was removed. The headless server
    binary stays `tunnel-pilot-cli`.
  - **OS keychain service**: `KC_SERVICE` is now `agent-portal` (desktop) /
    `agent-portal-cli` (server), not the upstream `tunnel-pilot`; the fallback file
    is `agent_portal_secrets.json`. This stops the fork's keychain probe/storage
    from sharing a namespace with the installed Tunnel Pilot's passwords.
  - **Autostart entry**: the autostart plugin is registered with the app name
    `Agent Portal` (not the Cargo package name), alongside the installed app's
    `Tunnel Pilot` HKCU Run entry, which was left intact.
  - **Visible names**: window and document titles, tray tooltip, tray menu title,
    startup log (`Agent Portal v2.5.0 starting`), About palette item, Settings
    version label, update notifications, safety notices and backup errors all say
    **Agent Portal**. Unknown/old references in upstream docs (`spec/`, `CHANGELOG.md`,
    `CUTOVER.md`) and CLI/server strings (`tunnel-pilot-cli`, `TUNNEL_PILOT_*`,
    the Unix CLI shim) were left for upstream sync.
  - **Stopped the dev instance** that was still running while the owner restarted
    Tunnel Pilot; no Agent Portal dev process was left running.
- **Verification**: `pnpm check`, `pnpm lint`, `pnpm test` (252, including 6
  `agentUrl` tests), `pnpm build`, `cargo check`, `cargo check --tests` and
  `cargo check --no-default-features --features server` green. `cargo test` is
  still blocked by status `0xc0000139` (above); `cargo clippy` is not installed
  for the stable MSVC toolchain here.
### Canvas workspace ergonomics + activity dots (2026-12-20)

First M1 run feedback: the Agents header/subtitle and top URL bar wasted space,
switching agents took several clicks, and there was no glanceable agent state.

- **Layout**: the Agents view is now a workspace: a narrow left agent rail (184px,
  collapsible to 52px; preference in `localStorage` key
  `agent-portal.agentRailCollapsed`) plus the main stage. Clicking an agent row
  switches the canvas in one click (it runs `prepare_agent`; the active agent is
  highlighted; a pulsing dot shows while connecting). The Agents title/subtitle
  and the permanent top URL bar are gone; cards are shown only while no canvas
  is open. The stage fills the rest of the content area edge to edge (the native
  webview overlays it).
- **Pairing link bar only when needed**: it appears while an agent needs
  sign-in (or when toggled with the key button in the rail), holds the input +
  Load, and hides once loading succeeds (`markActiveReady()`). After a pairing
  link loads, the bar's URL resets to the saved base URL; the link is not kept.
  Rail footer (only while canvas open): Reload, Open in browser, pairing-link
  toggle, Close.
- **Activity dots** (DSH-sidebar style): `ops::agents::activity` /
  `get_agent_activity` is a passive 5-second sample that never connects or
  disconnects a tunnel and uses the 2s probe timeout. Per-agent mapping:
  - green: direct / connected-forward agent reachable (any HTTP answer incl.
    401/403; the portal's probe is cookie-less) or a launch marked ready;
  - yellow: the portal needs your sign-in (an in-memory `needsSignIn` launch);
  - red: unreachable (network/5xx) or tunnel error;
  - gray: tunnel disconnected / forward missing, or not sampled yet;
  - pulsing gray: tunnel connecting or launch in progress.
  `AgentActivityStatus` = `ready | unreachable | tunnelDown | connecting`
  (`AgentActivityView` in `types.ts`/`ipc.ts`).
  - **Limit:** these dots reflect reachability/sign-in/tunnel activity, not
    DSH/OpenCode's model-level "question pending / done" state — the portal's
    backend has no agent credentials (tokens are never stored, PLAN §3.5). A true
    "question" indicator would need an agent-specific authenticated status API
    (or a sanitized read from the canvas page) as a follow-up.
### App not launching: stale WebView2 profile + dev autostart (2026-12-20)

Feedback: `pnpm tauri dev` started the process but no window appeared; the log showed
`failed to set tray icon … Access is denied` and `main window show attempted … hwnd=0
visible_after=false`.

- **Root cause:** another `agent-portal.exe` was still running and held the
  WebView2 profile (`%LOCALAPPDATA%\com.brianmoney.agentportal\EBWebView`), so the
  new process failed WebView2 creation with `HRESULT(0x800700AA) "The requested
  resource is in use."` Tauri's window/webview creation happens before our
  `.setup`, so the failure was silent (logging was only initialised inside setup)
  and the process lingered without a UI, keeping the profile locked for every
  later launch.
- **Early logging:** `run()` now installs the process-global log buffer and
  initialises tracing BEFORE the Tauri builder, with a default filter that also
  surfaces `wry`/`tao`/`tauri`/`tauri_runtime_wry` warnings, so boot-time
  window/webview failures are visible and the Logs tab starts at the first line.
- **Fail loud instead of lingering:** on Windows, if `show_window` finds no
  native window handle, it logs an ERROR, shows a native message box explaining
  that another Agent Portal process is holding the WebView2 profile, and exits
  with code 1 (a hidden zombie can no longer occupy the profile).
- **No dev autostart:** `platform::autostart::reconcile` now skips all OS
  launch-at-login registration when `cfg!(debug_assertions)`; a debug
  `target\debug\agent-portal.exe --minimized` entry was found in HKCU Run and
  removed. Use a release build for Launch at login. `launchAtLogin: true` in the
  config is harmless in dev (the debug build no longer registers).
- **Recovery for the stuck process:** an elevated stale instance cannot be
  killed from a medium-integrity shell; run `taskkill /F /IM agent-portal.exe`
  in an elevated terminal (or end it in Task Manager), then relaunch.
- **Verification:** `cargo build`, `cargo check --tests` green; clean launch
  pending the stale elevated process being ended by the owner.
### Agent groups, rail list return and edit shortcut (2026-12-20)

Feedback: clicking Agents while already there should show the agent list (+);
the left list needs a `...` edit shortcut; agents should share the connection
groups and list/collapse them in the left menu.

- **Clicking Agents while already on Agents** (with a canvas open) now calls
  `showAgentList()` in `agentWorkspace.ts`: it hides, but does not destroy, the
  loaded canvases and clears the active agent, so the Agents view shows the
  configured-agent cards again with Add. Picking an agent is still instant.
- **Rail `...` edit shortcut**: each non-compact agent row has a `...` button
  (`requestEditAgent`) that opens the Edit agent dialog. Like Add it switches to
  the Agents view from another view, and opens the dialog over the current
  canvas; the pairing link is still never saved.
- **Shared agent groups** (same `TunnelGroup` list as Connections):
  - `AgentConfig`/`AgentInput` gain `groupId` (Rust `#[serde(default)]`, so old
    configs load as Ungrouped). `ops::agents::validate_input` checks the group
    exists and, when `groupId` is omitted, **inherits the chosen forward's
    group**; `Some("")` explicitly means Ungrouped. A forward-backed agent must
    still use its forward's loopback listener; a direct tailnet-host URL leaves
    forward unset.
  - `ops::groups::delete_group` now also clears `groupId` on agents assigned
    to the deleted group (not only forwards) and persists/emits agents changed.
  - `AgentFormDialog` has a Group select (Ungrouped + shared groups). Choosing
    a forward sets its group; "Create agent..." from a Connections row passes
    the forward's group in the draft; the Connections group-delete confirm
    counts both tunnels and agents. Frontend type `AgentInput.groupId` is
    optional; `agentGroups.ts` (`groupAgentSections`) groups agents in display
    order with unknown/ungrouped last.
  - The left rail lists agents under collapsible group rows (chevron + swatch +
    name), and the Agents cards view uses the same collapsible sections. Group
    collapse is persisted on the shared group via `update_group` (same state as
    Connections); in compact mode the left rail stays a flat dot list.
- **Verification**: `pnpm check`, `pnpm lint`, `pnpm test` (262, including 4
  `agentGroups` tests), `pnpm build`, `cargo check`, `cargo check --tests`,
  `cargo build` green.
### Agents in the global left rail (2026-12-20)

Next feedback: the internal Agents rail was wasting space; the agent list now
lives under **Agents** in the main left menu, with Connections, Activity and
Settings moved to the bottom of that menu.

- The internal Agents rail is gone. The global left rail has an **Agents** section
  at the top: header (go to Agents view) + **+** (new agent) and the list of every
  agent with its activity dot directly under it. Clicking an agent row from any
  view switches to Agents and opens/switches that canvas in one click
  (`pendingAgentOpen` -> AgentsView effect). Existing canvases are kept per agent
  (show/hide, no reload).
- When a canvas is open, compact icon tools (Reload, Open in browser, pairing
  link toggle, Close) sit at the bottom of the Agents section; the active agent
  stays selected in the list. The pairing-link bar still appears only when toggled
  and hides itself after a successful load.
- **Connections, Activity, Settings** are in the bottom block of the left rail,
  above the Cmd+K Search cue, with existing shortcuts (1 Agents, 2 Connections,
  3 Activity, 4/, Settings).
- Shared orchestration lives in `src/lib/agentWorkspace.ts` (active agent, launch
  states, activity, loaded canvases, bounds, canvas URL, pairing bar; `runAgent`,
  `reloadActiveCanvas`, `openActiveInBrowser`, `closeActiveCanvas`,
  `removeAgent`, `teardownAgentCanvases`, `refreshAgentActivity`).
  `AgentsView.svelte` is now just the stage, cards, pairing bar and dialogs.
  Activity polling moved to the root `App.svelte` so rail dots update in every
  view. `requestAddAgent` in `stores/agents.ts` opens the New agent dialog from
  the rail's +.
- Leaving the Agents view closes all canvases and resets the active agent (rail
  tools disappear); cached canvas webviews reopen on the next agent click.
- **Verification**: `pnpm check`, `pnpm lint`, `pnpm test` (252), `pnpm build`
  green; frontend-only change (no Rust change).
### Widest pairing-link support (2026-12-20)

Feedback: the ohmydsh phone-pair link
`https://brian-desktop.mastodon-moth.ts.net/app/pair#<code>` was rejected; want as
many pairing-link formats as possible accepted.

- **`agentUrl.ts` (`splitAgentUrl`)** accepts:
  - DSH `?token=...`, OpenCode `/auth/connect/<code>`, DSH lan-pair
    `/pair-accept?pair=<token>`, short `/p/<digits>`, or any `http(s)` link with a
    query/fragment/pairing path;
  - **ohmydsh phone-pair** `https://<host>/app/pair#<code>` (fragment; may be a
    tailnet hostname) — saved base is its origin root, the full link loads once;
  - **ohmydsh app deep link** `ohmydsh://pair?u=<origin>&c=<code>` (QR payload)
    — converted to `<origin>/app/pair#<code>`;
  - **pasted terminal text** (e.g. a DSH `dsh web: http://...` line, with ANSI
    colours) — the URL is extracted; loopback without a scheme defaults to `http://`,
    non-loopback to `https://`. A plain loopback base still requires its explicit
    port and `localhost` is normalised to `127.0.0.1`.
- **Backend**:
  - `canvas::parse_agent_url` / `ops::agents::normalize_url`: a saved base may be
    loopback (`http://127.0.0.1:<port>/`) **or an agent's tailnet host**
    (`https://<host>/...`); credentials, query, fragment are still rejected when
    saved. A forward-backed agent must still use `http://127.0.0.1:<forward.localPort>/`.
  - `canvas::on_navigation` allows loopback plus the hosts a canvas was opened with
    or explicitly navigated to (`canvas_navigate`), so pairing links on a tailnet
    host load while agent content still cannot browse to other external hosts. The
    TCP pre-probe is only for loopback; tailnet hosts are left to WebView2.
  - `open_agent_url` uses the same URL validation; the canvas bar / "Open in
    browser" normalise a pasted link (including `ohmydsh://` deep links and DSH
    terminal lines) before loading.
- `AgentFormDialog` says **Add & open** / **Save & open** for any pairing link and
  shows the base URL that will be saved; the pairing link itself is never saved.
- **Limit**: an `ohmydsh://pair?...` deep link is loaded via its web equivalent
  (`<origin>/app/pair#<code>`); the WebView must be able to reach the link's host
  (for phone-pair, that is the tailnet hostname). Other agent pairing formats can
  be added as they come up.
- **Verification**: `pnpm check`, `pnpm lint`, `pnpm test` (258, 12 agentUrl
  tests), `pnpm build`, `cargo check`, `cargo check --tests`, `cargo build` green.
  Interactive run with the ohmydsh phone-pair link is next.
### Persistent canvases + no false yellow (2026-12-20)

Second feedback: switching agents reloaded the canvas page every time, and
the dot + yellow warning randomly appeared until Reload was pressed.

- **One native webview per agent** (`canvas/mod.rs`): labels are
  `agent-canvas-<safe agent id>`. `canvas_open(agentId, url, …)` creates the
  agent's webview on first use; for an existing webview it only shows and
  repositions it — **no navigation/reload on a switch**. `canvas_set_bounds`,
  `canvas_navigate`, `canvas_close` now take `agentId`; new `canvas_hide_all`
  (hide without destroying, kept loaded) and `canvas_close_all`.
  `CanvasHost` in `canvas.ts`/`ipc.ts` updated accordingly. Switching to an
  already-loaded agent is instant; closing the active canvas destroys only its
  webview and hides the others (still loaded); view teardown closes all.
  (A tab strip/status strip is still not built.)
- **No more random yellow dot + warning.** The cookie-less health probe gets
  401 from DSH/OpenCode even when the webview session is signed in, so
  `runAgent` no longer treats `needsSignIn` as a warning/link bar: the canvas
  opens normally, `linkBarOpen` is never auto-set (the rail's key button
  toggles the pairing bar manually), and a successful open/reload marks the
  agent ready. A non-secret `localStorage` marker
  `agent-portal.readyAgents` (ids → `true` only, no tokens) suppresses the
  `needsSignIn` activity dot for agents that have loaded before, so a persisted
  cookie session does not flicker yellow. Yellow is shown only for an agent
  that has never loaded and whose probe is 401/403. Backend
  `AgentActivityStatus` again has `needsSignIn` for 401/403.
  Limit as before: dots are reachability/sign-in/tunnel status, not DSH's
  model-level question state.
- **Dev-only note:** Vite HMR while editing `src/` reloads the portal page and
  remounts the view (closing/recreating child webviews); that is development
  tooling, not app behavior. After the last edit a reload/restart is expected.

- **Verification**: `pnpm check`, `pnpm lint`, `pnpm test` (252), `pnpm build`
  green; `cargo check` green for the new activity command.

- **First M1 interactive run (2026-12-20, owner):** added a Knowledge Forge admin
  UI agent and loaded it in the canvas; pasting the launch web address only after
  launch worked, but the yellow pairing hint stayed up (fixed: see the pairing
  flow above; pairing links can now be pasted when adding/editing, and the hint
  clears on load). The tunnel orchestration path was **not** exercised in this
  run — the tunnel was provided by Tunnel Pilot (the agent was treated as a
  direct URL); test a forward-backed agent next.

**Step 0 verified interactively (2026-12-20, by the owner).** Running
`scripts/dev-spike.ps1` from an interactive terminal opened the app window; the
dummy agent loaded in the native canvas (`http://127.0.0.1:43181/`), sign-in via
`/login` worked, and the canvas stayed signed in after reload and after the dev
process was stopped. Step 0 is complete: the native child-webview canvas, the
per-origin session, and WebView profile cookie persistence all work on Windows.

**How to run the step-0 test:** from an interactive terminal in the repo,

```powershell
Set-ExecutionPolicy -Scope Process Bypass -Force
. .\scripts\cargo-env.ps1
.\scripts\dev-spike.ps1
```

`scripts/dev-spike.ps1` starts the self-contained cookie-gated dummy agent
(`scripts/spike-dummy.mjs`, `http://127.0.0.1:43181/`) and then runs `pnpm tauri dev`;
on exit it stops the dummy. In the app's **Agents** tab, click **Open in canvas** with
the default URL: the pane should show "DUMMY AGENT — SIGNED OUT". Open
`http://127.0.0.1:43181/login` and click Reload: "DUMMY AGENT — SIGNED IN". Reload
the app window: it should remain signed in. The dummy logs requests (no secrets) to
`%TEMP%\agent-portal-dummy.log`.

- On the first run the user entered `127.0.0.1:43181` while the earlier dummy server
  (started from a tool background shell, outside the repo) was no longer listening, so
  opening the canvas had nothing to load. The dummy server is now self-contained and
  started with the app by `scripts/dev-spike.ps1`.
- `parse_loopback_url` now accepts a scheme-less `host:port` (defaults to `http://`),
  normalises `localhost` to `127.0.0.1` (origin-scoped session cookies), and validates
  credentials. `canvas_open` is async and probes the port over TCP first, returning
  `connection` error "nothing is listening on 127.0.0.1:43181 — start the agent or
  bring its tunnel up first" instead of showing a blank/dead WebView2 page.

Findings that changed the plan:

- **Fork app identifier must differ from upstream** (done: `com.brianmoney.agentportal`).
  With the upstream id, the dev app collided with the installed Tunnel Pilot
  (single-instance mutex, tray and config dir); a second instance exits/hides and the
  canvas work would share the upstream config dir.
- **Build environment on this machine** (also recorded in `AGENTS.md`):
  NASM is required by `russh` → `aws-lc-sys` and kept in project-local `.tools/`;
  MSVC `cl.exe` fails with D8050 on long debug paths (dev debuginfo disabled via
  `CARGO_PROFILE_DEV_DEBUG=false`); MSVC `lib.exe` fails with LNK1104 unless `TEMP`/`TMP`
  point at a short-lived dir; that dir must live **outside** the repo or Vite's watcher
  crashes with EBUSY on MSVC's transient `.tmp` files. `scripts/cargo-env.ps1` sets all
  of this up; PowerShell execution policy requires
  `Set-ExecutionPolicy -Scope Process Bypass` to dot-source it.
- Window/tray strings still say "Tunnel Pilot" in places (tray tooltip, startup log,
  About item); product naming pass can come with the M1 UI work.
- **Opening `http://localhost:1420/` in a browser is not the app.** That is the Vite dev
  server URL; upstream's bundle treats any plain browser as `tunnel-pilot-cli --web` and
  shows its admin-password login. Agent Portal is desktop-only, so `main.ts` now mounts a
  "Agent Portal is a desktop app" notice in browsers instead of the web login. The real
  UI is the native window `pnpm tauri dev` opens.
- Upstream's default `showInDock: false` made `show_window` set the Windows taskbar
  skip flag, so the native window could be missing from the taskbar (tray-only app
  design). `show_window` now clears `skip_taskbar` on Windows/Linux — the launcher window
  belongs in the taskbar.

## 9. Android future (constraints to honour now)

- Agent logic lives in Tauri-free Rust (`ops/agents.rs`, plain model structs), no Tauri
  types, Windows paths, tray or keychain assumptions in core logic.
- Canvas accessed through the frontend host contract, not Tauri webview APIs directly in
  components.
- Portable config/event/status payloads with stable ids.
- Later Android work (not now): foreground service to keep tunnels alive, Android
  Keystore for SSH identities, cleartext allowance for `127.0.0.1`, system WebView as
  canvas, deep-link shortcuts. Confirming `russh` cross-compiles for Android is a
  cheap early check.

## 9a. Android APK scaffolding (2026-12-23)

- **Build target:** `src-tauri/gen/android` is checked in (Tauri v2 mobile
  project, package `com.brianmoney.agentportal`); `docs/android.md` documents
  toolchain, local script, CI and release signing.
- **Rust split:** desktop-only modules are gated by Tauri's `desktop`/`mobile`
  cfgs where their APIs are unavailable on Android: tray, self-updater (mobile
  stub returns no update / install unsupported), child-webview canvas (Android
  stub opens the agent in the system browser via `tauri-plugin-opener`),
  launch-at-login (no-op), dock/taskbar policy (no-op), CLI socket/auto-install
  (desktop only). `lib.rs` has the `mobile_entry_point` attribute.
- **Canvas:** Android has no in-app child-webview canvas yet; the frontend
  detects Android (`isAndroid`) and routes agent opens to the system browser.
  The webview system-WebView host remains the next Android feature (PLAN §9).
- **Credentials:** the `keyring` crate has no Android backend, so Android uses
  the existing 0600 fallback secrets file (keychain warning shown); Android
  Keystore is still future work.
- **Network:** the Android manifest allows cleartext only for loopback
  (`127.0.0.1`, `localhost`) via `network_security_config.xml`; tailnet bases
  stay HTTPS. `tauri.android.conf.json` makes the main window visible at boot.
- **Verification (2026-12-23):** Android debug ARM64 APK built and packaged
  (`app-universal-debug.apk`); `cargo check` desktop and Android target green;
  interactive device test still pending.

## 9b. Tailscale Serve bootstrap (phase 1, 2026-12-24)

Loopback-bound agents need a bridge from the phone; on Android that bridge
should not be an SSH tunnel (per-host SSH passwords/keys are painful to
provision on a phone). Phase 1 adds a per-connection **`Start Tailscale
Serve on connect`** option (`startTailscaleServe`, `#[serde(default)]` on
`ForwardConfig`/`ForwardInput`):

- On tunnel (re)connect, after SSH auth + host-key pin and still in
  `Connecting`, the supervisor execs over the authenticated session
  (`ssh/serve.rs`): `tailscale serve status --json`; if an endpoint already
  serves `:<remotePort>` → `http://127.0.0.1:<remotePort>` it is **adopted
  untouched**, otherwise `tailscale serve --bg --https=<remotePort>
  http://127.0.0.1:<remotePort>` is started — the agent is served on its
  own port, so several agents (e.g. multiple DSH instances) share one host
  without colliding. (The first cut served everything on 443; a legacy 443
  handler therefore does not count as coverage and the per-port serve is
  started alongside it.) Missing `tailscale` binary = fatal `InvalidInput`
  (parks the tunnel with a clear message); other failures are transient
  `Connection` errors through the existing retry/park machinery. `Connected`
  is emitted only once serve is up, so `prepare_agent` waits for it with no
  extra plumbing.
- The SSH tunnel remains the desktop data path; serve is the phone path.
  Disconnect deliberately does **not** stop the serve (phase 1) — the serve
  persists on the host, so the phone opens a plain direct agent
  (`forwardId: null`, `https://<host>.ts.net:<remotePort>`) with zero SSH
  credentials. The agent config modal shows this URL for serve-enabled
  forwards (node name captured at ensure time, `sshHost`+port fallback).
- Caveat: a serve origin is a new origin: DSH/OpenCode sessions do not
  transfer from the loopback origin (one re-sign-in per origin).

## 10. Decisions log

- 2026-12-19: Desktop-first fork of tunnel-pilot; Android later as a native app sharing
  the Rust core. No browser portal. Native webview canvas, no iframes. Product display
  name changed to "Agent Portal"; updater endpoint repointed to the fork.
- 2026-12-19 (spike): bundle identifier changed from `com.kalfian.tunnelpilot` to
  `com.brianmoney.agentportal`. Reason: the installed upstream Tunnel Pilot uses the
  same identifier for its single-instance mutex, tray and config dir, so the dev fork
  collided with the already-running installed app and its window never appeared. The
  fork now has its own config dir (`%APPDATA%\com.brianmoney.agentportal`), so existing
  tunnel-pilot forwards are not picked up automatically — re-add them or import a backup.
- 2026-12-20: `AgentLaunch.tunnelStatus` is optional (`None` for a direct-URL agent)
  and carries an optional `error` string, so tunnel and probe failures stay visible
  per stage without losing the tunnel status; the UI shows them on the card.
- 2026-12-20: agent URLs are stored only as loopback base URLs; query/fragment
  rejected at save, so tokens/sign-in links can never be persisted. A pasted
  pairing/sign-in link can be entered in the Add/Edit agent URL field: the form
  splits off the base URL to save and opens the one-time link once in the canvas
  ("Add & open" / "Save & open"). The link is held in memory only, never saved,
  and the canvas bar shows the saved base URL afterwards.

### Forward churn fix: target refusal vs. tunnel failure + port conflicts (2026-12-21)

Feedback: a tunnel-backed agent's tunnel appeared and then repeatedly failed.
Root cause: the remote KF agent services on `aspereo-gpu` were not listening on
`127.0.0.1:40576` / `:40571` (those ports were dead), so every direct-tcpip
open was refused. `forward.rs` counted that as a dead-channel failure; 3 probes
(including the 5s activity poll) tore the healthy SSH tunnel down and reconnected
in a loop. Separately, `KF TikTok Marketing`'s local `:40576` was already owned
by the installed upstream Tunnel Pilot, so Agent Portal's bind failed and retried
three times per agent click.

- **Remote target refusal no longer kills the tunnel.** `ssh/forward.rs`
  (`counts_as_tunnel_failure`) ignores any `russh::Error::ChannelOpenFailure`
  while the SSH session is still open. Only a closed session, a transport/protocol
  error, or a channel-open timeout feeds `ForwardFailSignal`; a refused remote
  target surfaces as agent-unreachable and passive probes cannot churn the tunnel.
- **Local bind conflicts park immediately.** `error.rs` gains
  `AppError::PortInUse`; `ssh/engine.rs`'s `bind_local` returns it after the
  5×500ms `EADDRINUSE` window, naming the occupied `addr:port`, and the supervisor
  treats it as fatal (no auto-reconnect retries) so it parks in `error` until a
  manual retry. CLI maps it to `EXIT_OPERATION_FAILED`; web maps it to `409`;
  the TS `AppErrorKind` / transport allowlist include `portInUse`.
- **Tests:** forward unit test pins target-refusal classification; integration
  tests now cover a refused target keeping the tunnel connected (more than 3
  failures, no status leave from `connected`) and a bind conflict parking in
  `error` for longer than the auto-reconnect delay. `dead_channel_reconnects_*`
  was replaced because its old `ConnectFailed` premise is now intentionally
  agent-unreachable.
- **Still external:** start the KF admin agent services on `aspereo-gpu` at the
  configured ports (or update the agent URLs/forwards), and stop upstream Tunnel
  Pilot's conflicting KF forwards while Agent Portal uses those ports.
- **Verification:** `cargo check --tests` and
  `cargo check --no-default-features --features server --tests` green;
  `pnpm check`, `pnpm lint`, `pnpm test` (262) green. `cargo test` still exits
  `0xc0000139` (STATUS_ENTRYPOINT_NOT_FOUND) before running tests on this
  machine, so the new Rust tests compile but could not execute here.

### Canvas file dialogs: Save As + elevated WebView2 159 (2026-12-21)

Feedback: downloading a DSH session went straight to Downloads (no Save As), and
the composer `+` → add-file picker did not open at all.

- **Download Save As (app fix).** The canvas child webview now attaches
  `WebviewBuilder::on_download`: on `Requested` it opens a native Save As dialog
  with the suggested filename and starts in the WebView's default download
  folder, then sets the chosen path; cancelling the dialog prevents the download
  instead of silently writing to Downloads. It logs the chosen path and the
  finished state. The dialog uses `rfd::FileDialog` synchronously because this
  callback runs on WebView2's main thread — `tauri-plugin-dialog`'s blocking API
  re-posts to the main thread and would deadlock. `rfd` is a direct, optional,
  per-target dependency enabled by `gui` (common-controls-v6 on Windows, GTK on
  Linux, native on macOS), so the headless server build is unchanged.
- **Add-file picker blocked by an upstream WebView2 regression (not app code).**
  The app was launched from an **elevated** PowerShell (process integrity level
  High; the whole pnpm/cargo/agent-portal chain is elevated) on WebView2 Runtime
  **159.0.4402.72**. WebView2 159 has an upstream regression
  ([WebView2Feedback #5848](https://github.com/MicrosoftEdge/WebView2Feedback/issues/5848)):
  when the host process is elevated, `<input type="file">` file pickers (and the
  built-in Save Image/Link dialogs) do not open; non-elevated hosts work, and
  158.0.4370.61 worked elevated. DSH's `+` menu's File action calls its hidden
  file input, so the picker is suppressed by WebView2. The same regression
  explains why the old built-in download Save As was unavailable under elevation.
  Workaround: close Agent Portal and start it from a **normal, non-elevated**
  terminal (`pnpm tauri dev` from a PowerShell whose process is not run as
  Administrator; `cargo-env.ps1` works there too). This is not an app-side
  permission/DSH issue.
- **Launch error: Low integrity label on the workspace/executable (not profile/corruption).**
  The startup failure (`HRESULT(0x800700AA) The requested resource is in use.`)
  persisted with no stale process, no profile file holder (Restart Manager checked
  all 908 profile files), and even with a fresh profile. Token inspection of a
  launched app showed integrity `S-1-16-4096` (Low) while the shell was
  `S-1-16-8192` (Medium); the process therefore could not write
  `%APPDATA%\com.brianmoney.agentportal` (Access Denied) or use the WebView2
  profile. The cause was the DSH workspace's **Low Mandatory Label** inherited
  from `C:\Users\brian\AI-Projects` onto `agent-portal`, `src-tauri\target`,
  `target\debug` and the built executable; Windows launches a Low-labeled exe at
  Low integrity. `icacls` on the repo/build paths confirmed
  `Mandatory Label\Low Mandatory Level` with the `S-1-4-*` sandbox grant and
  Everyone delete-deny. Fix: set explicit Medium labels on
  `C:\Users\brian\AI-Projects\agent-portal`,
  `src-tauri\target`, `src-tauri\target\debug` with `(OI)(CI)Medium`, and the
  exe with `Medium`. After that a fresh build inherits Medium, the launched
  process is `S-1-16-8192`, and WebView2 creates the window. The original
  profile was restored (`EBWebView.backup-20261221-launch-repair` renamed back
  to `EBWebView`) and verified working at Medium integrity; a fresh profile
  created during testing is saved as `EBWebView.fresh-20261221-1233` and can be
  deleted. The profile/corruption hypothesis was wrong; the dialog and
  `startup-error.log` now report the real WebView2 detail and include the
  integrity-label fix commands.
- **Verification:** `cargo check --tests` and
  `cargo check --no-default-features --features server --tests` green;
  `cargo build --no-default-features --features gui` rebuilt the exe with a
  Medium label; launch log shows `main window show attempted … visible_after=true`
  and a live `agent-portal.exe` with WebView2 children. Interactive Save As and
  add-file dialog test is next; the app was left running.

### Second agent click swallowed by the global launch guard (2026-12-21)

Feedback: with both KF agents red (unreachable), clicking **KF TikTok
Marketing** enabled its tunnel and loaded; clicking **KF Admin UI**
immediately after did nothing — its tunnel stayed down until the owner
enabled it manually in Connections and clicked again.

Root cause is two-layered:

1. **Frontend (the swallowed click).** `runAgent` had a single global
   `launchingAgentId` guard (`if (get(launchingAgentId) !== null) return;`),
   so every click while ANY agent was preparing — the TikTok tunnel was
   still connecting and its probe still pending — was silently dropped,
   including the KF Admin UI click. By the time the user clicked again,
   the guard had cleared and the launch proceeded. The guard is now
   per-agent (`launchingAgentIds: Record<string, boolean>`): a repeat
   click on the *same* agent is still dropped, another agent starts
   immediately (the backend `prepare_agent` calls are independent, and
   `connect_forward` is safe concurrently — distinct ports, and
   same-port races resolve via `try_begin_start`).
2. **Config (why the manual tunnel was needed at all).** The saved
   `KF Admin UI` agent had `forwardId: null` with URL
   `http://127.0.0.1:40560/` (direct URL), while a `KF Admin UI` forward
   (127.0.0.1:40560 → remote 127.0.0.1:40560) exists in Connections. A
   direct agent never enables any tunnel, so even a successful first
   click would have probed a dead loopback port. Fix in the app: Edit
   the agent and pick the **KF Admin UI** tunnel forward (the URL
   auto-fills to `http://127.0.0.1:40560/`); do not rely on a manually
   started Connections tunnel. The TikTok agent (forward-backed,
   :40576) is why *its* click worked end-to-end.

- **Verification:** `agentWorkspace.test.ts` (new) pins both behaviors —
  a second agent launches while the first is still preparing, and a
  repeat click on the same agent drops. `pnpm check`, `pnpm lint`,
  `pnpm test` (264) green. Interactive re-test next: with both tunnels
  down, click KF TikTok Marketing, then immediately KF Admin UI — both
  tunnels should come up and the Admin UI canvas should load (after its
  forward is linked).

### Canvas switching reload + rail edit/add under the canvas (2026-12-21)

Feedback: switching between agents still fully refreshed the page; the
left-rail `...` (quick edit) did not load, and `+` worked only while
already on the Agents page.

Root causes and fixes (frontend only):

- **Switch re-prepared every time.** `runAgent` always ran `prepare_agent`
  (tunnel wait/retry + HTTP probe) before showing the canvas, and the
  previous agents persisted its look-to-feel backwards through
  `runAgent`. New `switchToLoadedAgent` in `agentWorkspace.ts`: when the
  agent already has a loaded canvas, it only calls `canvas_open` (show +
  reposition, no navigate) — `prepare_agent` is skipped, so no tunnel
  toggle and no page reload. First open (and a pairing-link save) still
  go through the full `runAgent` prepare + load path. Both the left rail
  (`App.svelte`, already on Agents) and `AgentsView`'s `pendingAgentOpen`
  effect use it.
- **Leaving the Agents view destroyed every canvas.** `{#key}` in
  `App.svelte` unmounts `AgentsView` on any view switch, and its
  `onDestroy` called `teardownAgentCanvases` → `canvas_close_all`,
  destroying every webview (and forgetting all `loadedAgentIds`). It now
  **hides** instead of closing: the webviews stay loaded in the background
  (so they don't float over Connections), `loadedAgentIds` survives the
  unmount, and returning / switching agents is show-only.
- **`...` / `+` opened a dialog under the native canvas.** Native child
  webviews are siblings *above* the portal DOM, so a `Dialog` rendered in
  the main webview sits underneath a visible canvas and looks dead. The
  add/edit effects and the card/empty-state edit buttons in `AgentsView`
  now call `hideCanvasesForDialog()` before setting the form, and
  `closeForm` / a no-pairing save re-show the active canvas
  (`reshowActiveCanvas`) — the webview stays loaded throughout, so the
  page state and sign-in survive editing. (Overlaying a modal *over* a
  native webview is not possible on Windows; hiding the canvas while its
  dialog is open is the workable equivalent of the requested "go to the
  Agents page and open settings".)
- **`+` from another view was dropped.** `agentAddRequested` was a
  boolean cleared by the view's effect; clicking `+` from Connections set
  it, `App.svelte` switched to Agents, but the effect ran and cleared it
  on the *pre-switch* mount (or the flag was consumed before the view
  mounted), so the dialog never opened. It is now a nonce payload
  (`{ nonce } | null`), consumed once by the mounted view — like
  `agentEditRequest` already was.
- **Verification:** `agentWorkspace.test.ts` pins the loaded-switch
  fast path (no `prepareAgent`, no navigate), the fresh-agent fallback,
  and the pairing-link forced launch. `pnpm check`, `pnpm lint`,
  `pnpm test` (267), `pnpm build` green.

### Release prep: new logo, v2.6.0, fork updater key (2026-12-21)

Prepared the first signed fork release (not yet tagged/committed):

- **Logo:** the owner's new 1254×1254 mark (`Downloads\agent-portal.png`, kept as
  `src-tauri/icons/icon-source.png`) regenerated the full Tauri icon set via
  `pnpm tauri icon` (32/64/128/256/512, ICO, ICNS, Store/Square tiles). The
  generated `android/`/`ios/` extras were removed (desktop-only MVP). Tray
  count/idle icons are painted in code (`tray/icon.rs`) and are unaffected.
- **Version bump 2.5.0 → 2.6.0** in `tauri.conf.json`, `src-tauri/Cargo.toml`,
  and `package.json` (Cargo.lock follows). Tags `v2.0.0`…`v2.5.0` are upstream's;
  the next fork tag must be `v2.6.0`.
- **Fork-owned updater key:** generated a fresh minisign keypair
  (`~/.tauri/agent-portal-updater.key` + `.pub`, password in
  `~/.tauri/agent-portal-updater.password` — outside the repo, never committed).
  New pubkey (minisign `9D851C6E6E582DBB`, replacing upstream's
  `E0A3BEC76D629B20`) is in `tauri.conf.json`; the private key + password were
  set as the `TAURI_UPDATER_PRIVATE_KEY` / `TAURI_UPDATER_KEY_PASSWORD` GitHub
  secrets on `brianmoney/agent-portal` via `gh secret set` (verified by name).
  Losing the local key files means re-keying (users re-download): back them up.
- **Release title:** `tauri-release.yml` `releaseName` now says
  "Agent Portal …" instead of "Tunnel Pilot …".
- **Formatting:** `cargo fmt` applied repo-wide (also fixed the drift CI's
  `cargo fmt --check` would have rejected).
- **To ship:** commit on `feat/agent-portal`, integrate to `master`, then
  `git tag v2.6.0 && git push origin v2.6.0` (owner pushes; agents never push).
  CI publishes a **draft** release — publish it manually on GitHub. Unsigned
  local builds: `pnpm tauri build --bundles nsis --config
  src-tauri/tauri.ci-gate.conf.json`.
- **Verification:** `cargo fmt --check`, `cargo check --tests` (gui + server),
  `pnpm check`, `pnpm lint`, `pnpm test` (267), `pnpm build` green.
  `cargo clippy` is not installed on this machine's toolchain (CI installs it);
  `cargo test` still exits `0xc0000139` here.

### Kind-aware activity signalling: working / waiting dots (2026-12-21)

Feedback: `kind` did nothing. Make it drive what the harness is doing —
working sessions (pulsing green), waiting for an answer (yellow), etc.

Verified live surfaces (2026-12-21):

- **OpenCode 2.3.2** exposes a cookie-less HTTP status surface on the same
  origin (the web UI itself runs there without any pairing cookie):
  `GET /api/session/active` → `{"data":{…}}` keyed by running session id
  ("sessions missing from the result are idle"), plus pending-prompt lists
  `GET /api/permission/request` and `GET /api/form` → `{"data":[…]}`.
  Probed live via `opencode api --standalone`: all three answer 200 with no
  cookie. (The public OpenAPI doc omits the permission/form paths; the
  binary strings + live 200s pinned them.)
- **DSH 0.2.2-rc.5** binds *every* route behind its launch-token cookie
  (`dsh-client-connection`: `/api` prefix + `/connect`; live probe of
  `127.0.0.1:43080` 401s `/`, `/api`, `/api/info`, `/api/status`,
  `/api/sessions`, `/api/health` alike). Its internal session state
  (`idle`/`prompting`, `turn/start`/`turn/end`, ACP
  `session.requestPermission`) is host-internal over a WebSocket RPC
  (`/api/remote.mux`) — no cookie-less HTTP status exists, and the SPA
  writes no `document.title` / DOM markers. So a DSH dot cannot be
  refined without either storing a secret (forbidden by PLAN §3.5) or
  injecting a watcher script into the canvas webview via
  `initialization_script` (Tauri API verified). Deferred: DSH stays
  reachability-only for now; the canvas-injection path is the follow-up.

Implementation (kind now branches the passive probe):

- `AgentActivityStatus` gains `working` / `waiting`
  (`state/models.rs`, `types.ts`).
- `ops::agents::activity`: after the reachability probe maps to `ready`,
  `refine_status` runs for `kind == opencode` only — active sessions > 0 →
  `working`; else any pending permission/form → `waiting`; else `ready`.
  A failed status read (auth/shape/transport) always falls back to
  `ready`: a status hiccup can never flip a healthy agent red/yellow, and
  the webview session (cookies) stays authoritative for sign-in.
- Frontend `agentDot`: `working` → green pulsing "Working…", `waiting` →
  yellow "Waiting for you"; both outrank plain reachable. `web` and `dsh`
  agents are unchanged (reachability + tunnel states only).
- **Tests:** `status_count` pins the `{"data":…}` envelope reduction
  (object map / array / missing / wrong-type). `cargo test` still exits
  `0xc0000139` on this machine, so the Rust tests compile-check only.
- **Verification:** `cargo check --tests`, `cargo check
  --no-default-features --features server --tests`, `pnpm check`,
  `pnpm lint`, `pnpm test`, `pnpm build` green. Interactive check next:
  start an OpenCode prompt (dot pulses green), trigger a permission
  prompt (dot goes yellow), let it finish (dot goes steady green).

### DSH activity watcher + dot precedence fix (2026-12-22)

Follow-up to the section above: the owner saw no working/waiting dots.
Two causes: (1) DSH was reachability-only by design (above), and (2) a
frontend bug — `agentDot` returned the `ready` launch phase *before* the
working/waiting cases, so any already-opened agent sat on a permanent
steady-green "Ready" and the OpenCode refinement never showed.

- **Precedence fix** (`agentWorkspace.ts`): `working`/`waiting` activity
  now outrank the `ready` launch phase (launch-phase failures still
  win). Regression tests pin all three orderings.
- **DSH watcher** (`canvas/mod.rs`): DSH-kind canvases get an injected
  `initialization_script` that polls the signed-in DOM every 2s —
  `[data-approval-key]` / `[data-question-key]` / `[data-plan-review-key]`
  present → `waiting` (checked first, stable data attributes in DSH's
  client bundles); the composer's stop affordance (`input.stop`,
  "Stop generating", localized, enabled + visible) → `working`; else
  `idle`. Only changes are reported, via
  `window.__TAURI_INTERNALS__.invoke('plugin:agent-activity|report', …)`
  to a new one-command plugin. Tauri 2.11 ACL-gates plugin commands
  from remote origins (`on_message` drops them without ACL), so a
  runtime capability (`agent-activity:allow-report`, scoped to that one
  canvas webview + agent origin) is registered at canvas creation —
  the main window never holds it. The handler re-validates: caller must
  be that agent's own canvas label, agent must still exist and be
  `kind=dsh`, state must be one of the three closed values; anything
  else is silently dropped. Reports land in `AppState::canvas_activity`,
  emit `agents://activity` (deduped), and `refine_status` applies them
  over a `ready` probe exactly like OpenCode's HTTP refinement. Canvas
  close/close-all clear the entry so a stale state cannot outlive its
  webview. No secret is stored — the probe stays cookie-less.
- **Frontend** (`events.ts`, `hydrate.ts`, `agentWorkspace.ts`):
  `onAgentsActivity` folds each report into the dot store immediately
  (`applyCanvasActivity`: working/waiting/idle refine ready/working/
  waiting entries; tunnel-down/unreachable are never overridden), so
  DSH dots react within ~2s instead of waiting for the 5s probe.
- **Verification:** `cargo check --tests` + `--features server`,
  `cargo fmt --check`, `pnpm check`, `pnpm lint`, `pnpm test` (274)
  green. Interactive check: open a DSH agent, send a prompt (dot pulses
  green within ~2s, yellow while a permission/question card is up,
  steady green when done); same for OpenCode.

### Canvas links open in the default browser (2026-12-22)

Feedback: links in the canvas did nothing. Root cause: `canvas::on_navigation`
returned `false` for every non-allowlisted host, so a clicked external
link was silently swallowed (and a clicked `mailto:` likewise); there was
also no `on_new_window` handler, so `target="_blank"` / `window.open(...)`
popups from agent pages could not open anywhere.

- **Disposition (`canvas/mod.rs` `nav_disposition`)**: same-agent http(s)
  (loopback or a remembered agent/tailnet host) navigates in place as
  before; any other http(s) host, and `mailto:`, open in the OS default
  browser via the existing `platform::browser::open_url` (the canvas stays
  put); everything else (`tel:`, `file:`, `javascript:`, `data:`, custom
  schemes, credential-bearing URLs, and `mailto:` with a literal newline in
  the query) stays blocked. The host allowlist never widens — a clicked
  *external* link goes to the real browser instead of being followed
  in-canvas, so agent content still cannot silently take the user
  off-agent.
- **Popups** (`WebviewBuilder::on_new_window`): same-agent URLs navigate
  the canvas in place (returning `Allow` would spawn a stray native
  window — the child webview has no window of its own); external/mailto
  go to the default browser; the response is always `Deny` so WebView2
  never opens a popup window. Known limit: a same-agent popup URL that
  *redirects* off-agent is blocked by `on_navigation` rather than reaching
  the browser (Tauri 2.11's `Webview` exposes only `navigate`, no chain
  form).
- **Logging**: external opens log the canvas label + scheme/host only
  (`external_url_summary`) — paths/queries/fragments (which can carry
  tokens) are never logged (§3.5). Blocked navigations keep their existing
  full-URL warning (they are dropped, never followed).
- **Tests**: `nav_disposition`/`external_url_summary` unit tests pin
  loopback-in-canvas, remembered-tailnet-in-canvas (and no inheritance by
  other canvases), external http(s)/mailto → browser, blocked schemes +
  credentials + mailto-smuggle, and redaction. (`cargo test` still exits
  `0xc0000139` here, so they compile-check only.)
- **Verification:** `cargo fmt`, `cargo check --tests` (gui + server,
  warning-free), `pnpm check`, `pnpm test` (275), `pnpm build` green.
  `pnpm lint` fails on a pre-existing Prettier drift in
  `src/lib/agentWorkspace.ts` (untouched by this change). Interactive
  check next: in a canvas, click an external link and a `mailto:` — both
  should open in the default browser with the canvas unmoved; click a
  `target="_blank"` same-agent link — it should load in the canvas.

### Left-menu reorder: agents within/across groups, groups themselves (2026-12-29)

Feedback: moving agents within groups and groups within the left menu should be
possible directly from the rail.

- **Backend (desktop commands; Tauri-free ops)**:
  - `ops::agents::assign_group` + `assign_agent_group(agent_id, group_id)` — moves an
    agent to a folder (`Some("")`/null = Ungrouped), validates the target group, and
    appends it last within the folder; persists and emits `agents://changed`.
  - `ops::agents::reorder` + `reorder_agents(ordered_ids)` — same contract as
    `reorder_forwards` (known ids in requested order, omitted appended in relative
    order, unknown ignored).
  - `ops::groups::reorder` + `reorder_groups(ordered_ids)` — reorders folders and
    renumbers `order` 0..n; added to the web dispatcher too (shared group state).
  - `AppState::replace_agents` RAM helper; unit tests for the pure reorder helpers and
    `assign_group` validation/ordering. `spec/02-ARCHITECTURE.md` §6.2/§6.10 updated.
- **Frontend**:
  - `ipc.ts`: `assignAgentGroup`, `reorderAgents`, `reorderGroups` typed wrappers.
  - `agentGroups.ts`: `orderedGroupIds`, `moveIdTo(ids, dragged, target, "before"|"after")`,
    `swapIds` (+ tests).
  - `App.svelte` rail: HTML5 drag-and-drop on agent and group rows (not in the
    compact/collapsed rail). Drop an agent on a same-group row to reorder (top/bottom
    half = before/after insertion line); drop it on another group's header/row to move
    it into that group; while dragging a grouped agent an explicit **Ungrouped** drop
    zone appears so it can be moved out. Drag a group row onto another group row to
    reorder groups. `Alt+ArrowUp/Down` reorders a focused agent within its group or a
    focused group among groups; an `aria-live` announcer describes moves. No optimistic
    store mutation — the backend event drives the order; failures show a toast.
- **Verification**: `pnpm check`, `pnpm lint`, `pnpm test` (294, incl. 16
  `agentGroups` tests), `cargo check`, `cargo check --tests` green.
  `cargo test` remains blocked by the known `0xc0000139` exit on this machine.

### Custom Windows title bar with centered active agent (2026-12-30)

Feedback: on Windows the native title bar showed `Agent Portal — <agent>`
left-aligned, but the active agent name should be centered. Windows' native title
bar cannot center its text, so the app now draws its own title bar there
(approved: app name left, active agent name centered, custom window controls
right), mirroring the macOS custom title bar. macOS behavior is unchanged.

- **Frontend:**
  - `lib/ui/platform.ts` adds `isWindows()`; `App.svelte` uses
    `customTitlebar = mac || win` so the titlebar renders on Windows too, with
    `class:win` (12px left padding vs 76px for the macOS traffic lights). The
    app name stays left and the active agent label stays absolutely centered at
    50% of the **full** titlebar width; macOS renders no window controls.
  - Windows adds a right-aligned `.window-controls` group
    (`data-tauri-drag-region="false"`, margin-left auto) with three real
    `<button type="button">` controls — Minimize (`minus`), Maximize/Restore
    (`maximize`/`restore`, switching with state, aria-label/title switch),
    Close (`x`) — with hover/active/focus-visible styles; close hovers
    `#E81123` with a white icon. `icons.ts` adds the Lucide `minus`,
    `maximize` and `restore` glyphs (restore reuses `copy`'s geometry).
  - `lib/ui/windowControls.ts`: Tauri-free at import; dynamically imports
    `@tauri-apps/api/window` behind the `isWeb` guard with try/catch.
    `minimizeWindow`, `toggleMaximizeWindow`, `closeWindow` are
    fire-and-forget and swallow/log errors; `trackMaximized(onChange)` reports
    initial `isMaximized()`, updates on `win.onResized`, and returns an
    unlisten cleanup (no-op on failure). `App.svelte` subscribes in `onMount`
    only when `win` and unlistens in `onDestroy`.
  - Drag, snap and double-click-maximize stay Tauri's built-in
    `data-tauri-drag-region` behavior (not reimplemented).
  - `windowTitle.ts` is untouched (native title still syncs for the taskbar).
- **Native chrome:** `lib.rs` setup, under `#[cfg(windows)]` and before the
  first show (window boots hidden), gets the `"main"` webview window and calls
  `set_decorations(false)`, logging a `tracing::warn!` on error rather than
  panicking. `tauri.conf.json` keeps `decorations: true` for macOS/Linux.
- **Capabilities:** `capabilities/default.json` adds
  `core:window:allow-minimize`, `core:window:allow-toggle-maximize` and
  `core:window:allow-is-maximized` (close/start-dragging were already granted;
  resize events come with `core:default`).
- **Docs:** `spec/05-UI-UX-SPEC.md` §3 + the §19 window-chrome resolution now
  describe macOS (custom transparent titlebar, centered agent name), Windows
  (custom frameless titlebar + custom controls) and Linux (native decorations).
- **Verification:** `pnpm check` (0 errors/0 warnings), `pnpm lint` (prettier
  + eslint clean), `pnpm test` (298 passing, 28 files), `cargo check` green,
  `cargo fmt --check` green (also collapsed one pre-existing rustfmt drift line
  in `src-tauri/src/platform/browser.rs`). GUI not run from a tool shell;
  interactive Windows check is next.

### Backup export/import includes agents (2026-12-30)

QoL: the existing tunnel backup export/import (desktop file path and web text)
now carries the Agents list too, with the same Replace/Merge semantics as
forwards/groups/variables.

- **Backup format (`storage/backup.rs`):** `BackupFile` gains `agents:
  Option<Vec<AgentConfig>>` (`#[serde(default)]`; current exports always write it,
  possibly empty; `BACKUP_VERSION` stays 2). Absent means a legacy pre-agents backup:
  Replace keeps the current agents (an unknown section must not wipe them) with
  dangling forward/group references cleared against the post-import state, and Merge
  adds none; an explicit `"agents": []` clears them on Replace. Verified by tests. Agents are base URLs only (no tokens/sign-in links) and are cloned as-is on
  export.
  `plan_import` now also returns the backup-forward-id -> final-forward-id map
  (Replace identity; Merge id dup -> its id, natural-key dup -> existing forward
  id, new -> its id). `ImportResult` gains `agentsImported`/`agentsSkipped`
  (`imported`/`skipped` stay forwards-only).
- **Agent planning (`ops/backup.rs`):** pure `plan_agent_import` reuses the shared
  `ops::agents` validation helpers (now `pub(crate)`): `normalize_name`,
  `normalize_url` (http(s) only, no credentials/query/fragment, loopback port,
  localhost -> 127.0.0.1, *.ts.net http -> https), `normalize_health_path`.
  Invalid entries are dropped; non-uuid/duplicate ids get a fresh uuid v4;
  duplicate case-insensitive names within the backup keep the first (valid ids are
  canonicalized to lowercase uuids). Replace replaces the agents list; Merge
  appends agents whose id and case-insensitive name are absent, counting skipped
  duplicates. A legacy backup without `agents` leaves current agents untouched. References are sanitized against
  post-import forwards/groups: `groupId` must name a final group else None;
  `forwardId` is remapped through the id map, must name a final forward, and
  must match that forward's loopback listener/bind (shared
  `forward_listener_matches`, the same rules as `check_forward_listener`) else
  None (agent stays a direct-URL entry). A forward's group is never inherited.
  No agent secrets exist to strip.
- **Apply (`ops/backup.rs::import_backup_bytes`):** holds `lock_agents()`
  alongside `lock_variables()` (no other path locks both), replaces/persists/emits
  agents with forwards/groups; Replace still stops live tunnels first. The log
  line includes agent imported/skipped counts.
- **Frontend:** `types.ts` `BackupFile.agents?` + `ImportResult` agent counters;
  `SettingsView.svelte` export/import-mode/confirm copy mentions agents; import
  toast reports `Imported N tunnels[, M agents]` plus skipped counts (unchanged
  wording when no agents). Tests/mocks updated + toast assertions added.
- **Docs:** `spec/04-DATA-MODEL.md` §11 (format/TS/shape/rules),
  `spec/02-ARCHITECTURE.md` §6.5 (`ImportResult` shape + export note),
  `spec/05-UI-UX-SPEC.md` backup copy/dialog summary.
- **Verification:** `pnpm check` 0 errors/0 warnings; `pnpm lint` clean
  (prettier + eslint); `pnpm test` 299 passing (28 files); `cargo check` green;
  `cargo check --tests` green; `cargo fmt --check` green; `cargo clippy
  --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings` green.
  `cargo test` running is still blocked on this machine by the known
  `0xc0000139`; GUI not launched.

### Left-menu auto-hide setting (2026-12-30)

Feedback: the left menu auto-collapsed to icons after a hard-coded 30s with no
way to turn it off or change the wait. It is now a persisted Settings preference.

- **Backend (`state/models.rs`):** `AppSettings` gains `rail_auto_hide: bool`
  (serde default `default_true`, so true preserves the old behavior) and
  `rail_auto_hide_sec: u32` (serde default `default_rail_auto_hide_sec` = 30),
  both in `impl Default`; every field keeps its per-field `#[serde(default)]
  merge pattern. Partial settings tests assert the new defaults.
- **Frontend types:** `AppSettings` gains `railAutoHide: boolean` and
  `railAutoHideSec: number`; all test fixtures updated.
- **Behavior (`App.svelte`):** the timeout is derived from `$settings`
  (`railAutoHide ?? true`, `railAutoHideSec ?? 30`), clamped to 1..=3600 whole
  seconds before `× 1000` so a hand-edited config cannot loop instantly or
  overflow. The idle effect tracks `navCollapsed`, `railAutoHide` and
  `railAutoHideSec`: turning auto-hide off cancels the timer, turning it on or
  changing the wait re-arms with the new delay. Off never auto-collapses; the
  manual chevron toggle and clicking a rail item still expand it; listeners,
  cleanup, localStorage persistence and compact (<640px) icon-only behavior are
  unchanged.
- **Settings UI (`SettingsView.svelte` + `Input.svelte`):** Appearance gets an
  "Auto-hide left menu" Toggle (sub: "Collapse the menu to icons after a period
  of inactivity.") before OLED black, followed by an animated `.sub-options`
  block with a "Wait (seconds)" number `Input` (110px field, min 1, max 3600,
  step 1, disabled when off, aria-label "Auto-hide wait in seconds"). `Input`
  gains an optional `onchange?: (value: string) => void` prop. The wait uses a
  writable-derived local string draft that re-syncs from
  `$settings.railAutoHideSec` when settings advance (typing never changes the
  store; lint's `svelte/prefer-writable-derived` prefers this over
  `$state` + `$effect`); on commit (blur/Enter) it parses an integer, falls
  back to the current setting for empty/NaN, clamps to 1..=3600, patches only
  when changed, and always snaps the draft back to the canonical value.
- **Tests:** `SettingsView.svelte.test.ts` covers toggling the switch
  (`railAutoHide: false`), sub-options open/enabled when on, input disabled
  when off, and commits for 45 → 45, 0 → 1, 99999 → 3600.
- **Docs:** `spec/04-DATA-MODEL.md` §3 (struct/TS/defaults table) and
  `spec/05-UI-UX-SPEC.md` §2 + §6 (auto-hide row, wait sub-option, behavior).
- **Verification:** `pnpm check` 0 errors/0 warnings; `pnpm lint` clean
  (prettier + eslint); `pnpm test` 305 passing (28 files); `cargo check` green;
  `cargo check --tests` green; `cargo fmt --check` green; `cargo clippy
  --all-targets -- -D warnings` green. `cargo test` remains blocked by the
  known `0xc0000139` on this machine; GUI not launched.

### CI: Android + CLI workflows disabled (2026-12-30)

Feedback after the 2.7.0 PR checks failed (`android` and `cli-headless`): the
CLI product is not germane to Agent Portal (users can just use upstream
tunnel-pilot), and Android is shelved for now, so stop spending CI minutes on
them.

- `.github/workflows/android-build.yml`: removed the push/pull_request triggers
  — manual `workflow_dispatch` only (shelved; kept for when Android resumes).
- `.github/workflows/tauri-build.yml`: removed the `cli-headless` job; the PR
  gate now runs only the desktop `build` matrix (windows-latest, ubuntu-latest).
- `.github/workflows/tauri-release.yml`: removed the `cli` job, so tag releases
  publish the desktop bundles only (no `tunnel-pilot-cli-*.tar.gz` archives).
- `.github/workflows/test-install.yml`: dropped the CLI installer unit test.
- Server-product code/specs are untouched (still builds locally with
  `--no-default-features --features server` if revived).
- Verification: workflow YAML parses cleanly (prettier); no Rust/TS changed.
