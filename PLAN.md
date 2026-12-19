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
| 0 | Spike: build/run fork on Windows; hardcoded agent URL in Tauri child webview; verify DSH token sign-in + OpenCode pair sign-in; cookie persistence across app restart; decide child webview vs WebviewWindow | Canvas approach proven on this machine |
| 1 | Launcher + tunnel orchestration (`ops/agents.rs`, commands, types, Agents view, create-from-forward); "Open" in system browser first | One click brings a tunnel up and opens a configured agent in the browser; usable MVP |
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

## 8. Android future (constraints to honour now)

- Agent logic lives in Tauri-free Rust (`ops/agents.rs`, plain model structs), no Tauri
  types, Windows paths, tray or keychain assumptions in core logic.
- Canvas accessed through the frontend host contract, not Tauri webview APIs directly in
  components.
- Portable config/event/status payloads with stable ids.
- Later Android work (not now): foreground service to keep tunnels alive, Android
  Keystore for SSH identities, cleartext allowance for `127.0.0.1`, system WebView as
  canvas, deep-link shortcuts. Confirming `russh` cross-compiles for Android is a
  cheap early check.

## 9. Decisions log

- 2026-12-19: Desktop-first fork of tunnel-pilot; Android later as a native app sharing
  the Rust core. No browser portal. Native webview canvas, no iframes. Tunnel-pilot
  bundle identifier `com.kalfian.tunnelpilot` kept for the MVP so existing configs load;
  product display name changed to "Agent Portal"; updater endpoint repointed to the fork.
