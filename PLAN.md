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
