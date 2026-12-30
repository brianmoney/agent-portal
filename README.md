<p align="center">
  <img src="src-tauri/icons/icon.png" alt="Agent Portal" width="128">
</p>

<h1 align="center">Agent Portal</h1>

<p align="center">
  <strong>Configure your coding agents once. Then it's a single click.</strong>
</p>

<p align="center">
  One click brings the SSH tunnel up, waits for the agent, and loads it in the built-in
  canvas — signed in, exactly where you left it. Switch between DSH, OpenCode, and every
  other web agent instantly, with live dots telling you which ones are working, waiting
  for you, or down. <em>Voilà</em> — your whole agent fleet, behind one tray icon.
</p>

<p align="center">
  <a href="https://github.com/brianmoney/agent-portal/releases/latest"><img src="https://img.shields.io/github/v/release/brianmoney/agent-portal?label=latest%20release" alt="Latest Release"></a>
  <img src="https://img.shields.io/badge/Rust-Tauri%20v2-orange?logo=rust&logoColor=white" alt="Rust + Tauri v2">
  <img src="https://img.shields.io/badge/frontend-Svelte%205%20%2B%20TS-ff3e00?logo=svelte&logoColor=white" alt="Svelte">
  <img src="https://img.shields.io/badge/license-MIT-green" alt="License">
  <img src="https://img.shields.io/badge/Windows-supported-brightgreen?logo=windows&logoColor=white" alt="Windows (MVP)">
  <img src="https://img.shields.io/badge/Android-debug%20APK-blue?logo=android&logoColor=white" alt="Android (debug APK)">
</p>

<p align="center">
  <a href="#download"><b>Download Agent Portal v2.7.0</b></a> ·
  <a href="#why-agent-portal">Why Agent Portal?</a> ·
  <a href="#agents">How agents work</a> ·
  <a href="#android">Android</a> ·
  <a href="#features">Tunnel engine features</a> ·
  <a href="#build-from-source">Build from source</a>
</p>

<p align="center">
  <img src="docs/screenshots/agents.png" alt="Agent Portal — grouped agents in the left rail with a DSH canvas open" width="100%">
</p>

<p align="center">
  <em>The left rail lists every agent under its shared group with a live status
  dot; the canvas (right) is a native webview — no iframe, no browser juggling, session intact.</em>
</p>

---

## Why Agent Portal?

If you run coding agents on remote boxes — DSH on your GPU server, OpenCode over Tailscale,
a homelab harness behind SSH — you know the ritual: open a terminal, start the tunnel, wait,
find the right port, paste a pairing link, hunt for the right browser tab, re-sign-in every
time the agent restarts. **Agent Portal deletes that ritual.**

- **One click, end to end.** Click an agent: its tunnel connects, Agent Portal waits for it,
  probes the agent, and opens it in the canvas. Tunnel down? It comes up by itself.
- **Configure once, forever.** Name, kind (DSH / OpenCode / web), tunnel, group, URL — set it
  up a single time. Cookies persist in the webview profile, so sign-ins survive restarts.
- **Switch without reloading.** Each agent keeps its own loaded canvas. Jump DSH → OpenCode →
  back in one click each: page state, scroll, half-written prompts — all still there.
  Previously-ready agents are even preloaded in the background at boot, so the first click
  is instant too.
- **See who's busy before you click.** Live activity dots for **both DSH and OpenCode**:
  pulsing green = working, yellow = waiting for your answer, green = reachable,
  red = down, gray = tunnel asleep. When a working session goes idle again you also get a
  desktop "session finished" notification. No more clicking into five agents to find the
  one that needs you.
- **Paste any pairing link.** DSH `?token=…`, OpenCode `/auth/connect/…`, ohmydsh
  phone-pair, `ohmydsh://` QR payloads, even a whole `dsh web:` terminal line — paste it
  once; only the base URL is saved, the one-time link is used and forgotten. Tokens are
  never stored, logged, or backed up.
- **Reach loopback agents from your phone.** Enable **Start Tailscale Serve on connect**
  on a connection and Agent Portal ensures `tailscale serve` on the host exposes the agent
  at `https://<host>.ts.net:<port>` — then open it from the Android app as a direct agent
  with **zero SSH credentials** on the device. See [Android](#android).
- **Built on a real tunnel engine.** Agent Portal is a fork of
  [Tunnel Pilot](https://github.com/kalfian/tunnel-pilot): tray-first SSH port forwarding
  with auto-reconnect, host-key pinning, keychain credentials, groups, command palette, and
  minisign-signed auto-updates — now with an agents layer on top.

## Agents

### One-click launch

Click an agent in the rail (or its card): Agent Portal connects its tunnel forward, waits
for `connected`/`error`, probes `GET <agent><healthPath>`, and only then opens the canvas —
tunnel auth errors, unreachable agents, and sign-in needs each get their own distinct,
actionable state. Direct-URL agents skip the tunnel entirely. Leaving and returning to the
Agents view never reloads a canvas that is already loaded.

### Native canvas, persistent per agent

One native child webview per agent (WebView2 on Windows) overlaid on the stage — never an
iframe, so per-agent cookies/tokens and origin-scoped sessions work exactly as in a browser.
Switching shows/hides; it never reloads. Leaving the Agents view hides (not closes) them,
so returning is instant. Previously-ready agents are preloaded hidden at boot.

Downloads from agent pages get a native Save-As dialog. Links clicked inside an agent page
that leave the agent (external sites, popups, `mailto:`) open in your default browser — the
canvas itself never navigates off-agent. Clicking **Agents** again returns to the card list
with **+**; loaded canvases wait in the background.

### Activity dots that mean something

Every 5 seconds the rail samples each agent passively (never connects a tunnel): green
reachable, red unreachable/tunnel error, gray tunnel down, pulsing gray while connecting.
For **DSH and OpenCode** the dot refines further from the signed-in canvas itself — a DOM
watcher injected into the agent page reports working/waiting roughly every 2 seconds:
**pulsing green = working**, **yellow = waiting for your answer** (a permission request, a
question, a plan review). Yellow can also mean "may need sign-in", but only until the agent
has loaded once — a remembered ready marker suppresses the false alarm that cookie-less
401 probes would otherwise cause. When a working session finishes (≥10s of work, then
idle), you get a desktop notification. `web` agents stay reachability-only. See
[PLAN.md](PLAN.md) for details.

### Shared groups

Agents live in the same collapsible groups as tunnels (left rail and cards alike). Picking
a tunnel forward inherits its group; "Create agent…" from any Connections row prefills name,
URL, and group in one click.

### Pairing-link friendly

Add/edit accepts a base URL _or_ any pairing/sign-in link (DSH token, OpenCode connect,
lan-pair, ohmydsh phone-pair, `ohmydsh://` deep links, pasted terminal lines): only the base
URL is saved. A link pasted in the canvas bar loads once and is never kept. Sign-in links
are secrets — nothing token-like is persisted, logged, emitted, or backed up, ever.

### Stable ports, direct URLs, and Tailscale Serve

Forward-backed agents pin `http://127.0.0.1:<port>` (the port is enforced to match the
forward), so cookies and DSH's authority-bound sessions survive restarts. Direct
tailnet-host URLs are supported too (`https://<host>/…`).

Most agents bind to `127.0.0.1` on their host, unreachable except through a tunnel. For
those, a connection can carry **Start Tailscale Serve on connect**: on tunnel start,
Agent Portal checks `tailscale serve` on the host over the SSH session and starts it if
needed — serving on the agent's **own port** (`https://<host>.ts.net:<port>`), so several
agents (e.g. multiple DSH instances) can share one host. An already-running serve is
adopted untouched, and disconnecting deliberately does not stop it. The agent config modal
shows the Tailscale URL for serve-enabled forwards. One caveat: the serve origin is a new
origin, so sessions do not transfer from the loopback origin (one re-sign-in per origin).

### The left rail auto-hides

By default, after 30 seconds without key presses (or clicks/scrolls) the rail folds away
to just the destination icons — Agents, Connections, Activity, Settings. Clicking any icon
brings the menu back; a chevron at the rail foot collapses/expands it manually, and the
preference is remembered across restarts. Tune it in **Settings → Appearance → Auto-hide
left menu**: turn it off (the rail then stays open) or change the idle wait in seconds
(1–3600). In collapsed mode each agent is a small tile: a 1–2 letter
monogram (DK, KT, KA…), a group-colour edge, and the activity dot as a corner badge — so
you can still tell agents apart at 52px wide.

## Download

Grab the latest Windows installer from
[**GitHub Releases**](https://github.com/brianmoney/agent-portal/releases/latest)
(`Agent Portal_2.7.0_x64-setup.exe`), run it, and configure your first agent:

1. **Connections** — add (or reuse) the SSH forward your agent needs.
2. **Agents → +** — name it, pick its kind (DSH / OpenCode / web), choose the tunnel
   forward, and paste the base URL **or** its pairing link.
3. Click the agent. Voilà — tunnel up, agent loaded, signed in.

> Desktop is **Windows for the MVP** (see [PLAN.md](PLAN.md)). Release CI also builds
> macOS and Linux bundles, which are less tested. First launch shows SmartScreen ("Windows
> protected your PC") because the installer is unsigned — click **More info → Run anyway**.
> In-app updates are minisign-signed and verified regardless.

> **Coming from installed Tunnel Pilot:** Agent Portal uses its own config dir
> (`com.brianmoney.agentportal`) so it runs beside the upstream app without touching its
> tunnels, tray, or keychain — your existing forwards are **not** picked up automatically.
> Re-add them, or export a backup from Tunnel Pilot and import it here (passwords are
> excluded from backups and must be re-entered).

## Android

Agent Portal has a Tauri v2 Android app (`src-tauri/gen/android`, package
`com.brianmoney.agentportal`) that shares the Rust core and Svelte UI. On Android,
clicking an agent runs the same launch orchestration and opens the agent in the **system
browser** — there is no in-app canvas yet (that's future work; see [PLAN.md](PLAN.md) §9).

The recommended way to reach loopback-bound agents from the phone is **Tailscale Serve**
(described under [Agents](#stable-ports-direct-urls-and-tailscale-serve)): enable it on
the connection from desktop, then on the phone add the agent as a **direct** agent
(`https://<host>.ts.net:<port>`, no forward). No SSH credentials ever touch the device —
just the official Tailscale app signed in. SSH tunnels from the phone also work today
(passwords fall back to an owner-only file; Android Keystore is future work).

> **Status:** debug APKs are built by CI as unsigned workflow artifacts and by
> `scripts\android-build.ps1` locally — there is no signed release APK yet, and an
> interactive device test is still pending. See [docs/android.md](docs/android.md) for
> toolchain, signing, and build details.

## Features (tunnel engine)

Agent Portal inherits Tunnel Pilot's mature tunnel engine:

- **System Tray** — Lives in the system tray (Windows/Linux) or menu bar (macOS); dynamic
  tray icon shows the active connection count.
- **Quick Toggle** — Turn SSH tunnels on/off from the tray menu or the window with colored
  status indicators (connected / connecting / error / disconnected).
- **Full CRUD** — Add / edit / duplicate / delete tunnel configurations; drag to reorder or
  drag a tunnel between groups; edit from each row's actions.
- **Command Palette (Ctrl/⌘K)** — Fuzzy-search every action: connect/disconnect, jump to a
  view, toggle theme, check for updates, and more.
- **Groups & Tags** — Organize tunnels into collapsible groups and filter by tag;
  start/stop a whole group at once.
- **Password & Identity File Auth** — SSH password or identity file. Passwords are stored
  in your **OS keychain** (Keychain / Windows Credential Manager / Secret Service), with an
  owner-only (`0600`) plaintext fallback file when no keychain is available — prefer
  identity files on such machines. The fork's keychain service is `agent-portal`
  (fallback file `agent_portal_secrets.json`), distinct from upstream's.
- **Variables** — Define a username or password once and reuse it across tunnels: write
  `{{DB_USER}}` in a tunnel's SSH username, or pick a **secret variable** as its password.
  Rotate a shared login by changing one variable; live tunnels pick it up on their next
  connection (they show "reconnect to apply"). Secret values live in the keychain and are
  never displayed, returned by the API, or written to backups, and a secret is only sent
  to the SSH servers it is allowed on (the web UI asks for the value once before allowing
  a new server).
- **Host-Key Pinning** — Each tunnel pins its SSH server's host key on the first connection
  (and honours your `~/.ssh/known_hosts`, read-only). A changed key is refused — never
  retried automatically — and shown with both fingerprints until you verify and trust it,
  so an impostor server cannot receive your password or traffic.
- **Auto-Reconnect & Keep-Alive** — Configurable backoff, SSH keep-alive liveness, and
  wake-from-sleep recovery.
- **Backup & Restore** — Export/import configurations as JSON (tunnels, groups, variables
  and agents; passwords excluded for security, identity file paths included).
  Non-destructive **merge** or **replace** import.
- **Launch at Login** — Start Agent Portal automatically when you log in (release builds
  only; debug builds deliberately skip autostart registration).
- **Signed Auto-Updates** — Update bundles are **minisign-signed** and verified against a
  public key embedded in the app before install (see [Security & signing](#security--signing)).
- **Copy SSH Command** — Copy the equivalent `ssh -N -L …` command for any tunnel.
- **Logs Viewer** — In-memory activity log (last 500 entries) with copy/clear.
- **Window geometry** — The main window's position and size are remembered and restored.
- **CLI / automation (macOS & Linux)** — Control the running app from a terminal or a
  script. See the [upstream reference appendix](#appendix-upstream-tunnel-pilot-reference).
- **Multi-platform** — Windows desktop is the tested MVP; macOS/Linux desktop bundles are
  built by release CI (less tested); Android debug APK as above.

<p align="center">
  <img src="docs/screenshots/connections.png" alt="Connections — grouped tunnels" width="30%">
  <img src="docs/screenshots/settings.png" alt="Settings" width="30%">
  <img src="docs/screenshots/add-tunnel.png" alt="Add tunnel" width="30%">
</p>

<p align="center">
  <img src="docs/screenshots/tray-menu.png" alt="Native tray menu" width="24%">
  <img src="docs/screenshots/command-palette.png" alt="Command palette (Ctrl/⌘K)" width="46%">
</p>

## Tech stack

- **Backend / core**: Rust + [Tauri v2](https://tauri.app), [`russh`](https://crates.io/crates/russh) for the SSH engine and port forwarding, `tokio` async runtime, [`keyring`](https://crates.io/crates/keyring) for OS-keychain credential storage.
- **Frontend**: Svelte 5 + TypeScript + Vite, talking to Rust over Tauri's typed IPC.
- **Updater**: `tauri-plugin-updater` with minisign-signed bundles, published to GitHub Releases.

## Build from source

Requirements: [Rust](https://rustup.rs) (stable), [Node.js](https://nodejs.org) 22+, and [pnpm](https://pnpm.io).

```bash
git clone https://github.com/brianmoney/agent-portal.git
cd agent-portal
pnpm install

# Run in development (hot-reload) — Windows desktop is the MVP target
pnpm tauri dev

# Build release bundles for the current OS (signed releases come from CI:
# tag a v2.* version; the draft release is published manually afterwards)
pnpm tauri build
```

Windows build notes: dot-source `scripts\cargo-env.ps1` first (puts the
project-local NASM + short TEMP on PATH so `aws-lc-sys`/MSVC link), keep the
build temp **outside** the repo, and run the app from an interactive terminal
(tool-launched shells sit on a hidden window station). Unsigned local builds
skip updater signing via the CI-gate config:

```powershell
pnpm tauri build --bundles nsis --config src-tauri/tauri.ci-gate.conf.json
```

**Linux** additionally needs the Tauri system dependencies:

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev \
  libayatana-appindicator3-dev libssl-dev libxdo-dev build-essential curl wget file
```

**Android** APK: see [docs/android.md](docs/android.md) (`.\scripts\android-build.ps1`
on Windows; JDK 17 + Android SDK/NDK required).

### Tests

```bash
pnpm check                                             # svelte-check
pnpm test                                              # frontend (Vitest)
pnpm lint                                              # prettier + eslint
cargo test --manifest-path src-tauri/Cargo.toml --tests  # Rust core
```

## Security & signing

Agent Portal has **two independent signing tiers** — keep them straight:

| Tier                                                                          | Protects                                                                                                                                 | Status                                                                                                                                   |
| ----------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| **Updater bundle signing (minisign)**                                         | Self-update integrity — each update bundle is verified against a public key embedded in the app; tampered/unsigned bundles are rejected. | **Enabled** (free, self-generated keypair).                                                                                              |
| **OS code-signing / notarization** (Apple Developer ID, Windows Authenticode) | Gatekeeper / SmartScreen at _install_ time.                                                                                              | **Skipped** — open-source and unfunded; certs cost money. Use the [first-launch workarounds](#first-launch--unsigned-build-workarounds). |

So: **auto-updates are always signed and verified**, even though the installer itself is unsigned. Enabling OS code-signing later is a drop-in change if the project ever gets funding.

Other notes:

- SSH passwords are stored in your **OS keychain** (encrypted local fallback only when no keychain is present).
- Passwords are **never** included in backup exports — after importing a backup you must re-enter passwords.
- Identity file paths are stored as references (not copied) and are included in backups.

## Appendix: upstream Tunnel Pilot reference

> Everything below is the **upstream Tunnel Pilot** documentation, kept because Agent
> Portal is built on that engine. It is **not** Agent Portal install guidance: the curl
> installers and release links below fetch **upstream** Tunnel Pilot (binary
> `tunnel-pilot`), not Agent Portal (binary `agent-portal`). For Agent Portal itself, use
> [Download](#download) above. The headless `tunnel-pilot-cli` server product is likewise
> upstream scope — out of scope for this fork (see [PLAN.md](PLAN.md)).

### Install (upstream)

Download the latest build for your OS from [**GitHub Releases**](https://github.com/kalfian/tunnel-pilot/releases/latest):

| OS          | Artifact                    | Install                                                                          |
| ----------- | --------------------------- | -------------------------------------------------------------------------------- |
| **macOS**   | `.dmg`                      | Open the `.dmg`, drag **Tunnel Pilot** to `/Applications`.                       |
| **Windows** | `.exe` (NSIS installer)     | Run the installer and follow the prompts.                                        |
| **Linux**   | `.AppImage`, `.deb`, `.rpm` | AppImage: `chmod +x` then run. `.deb`/`.rpm`: install with your package manager. |

Or from a terminal (macOS / Linux / WSL), and to remove it again:

```bash
curl -fsSL https://kalfian.github.io/tunnel-pilot/install.sh | bash
curl -fsSL https://kalfian.github.io/tunnel-pilot/uninstall.sh | bash          # keeps your forwards
curl -fsSL https://kalfian.github.io/tunnel-pilot/uninstall.sh | bash -s -- --purge   # deletes them too
```

On a server, install [Tunnel Pilot CLI](#tunnel-pilot-cli-server-upstream) instead.

### First launch — unsigned build workarounds

**Tunnel Pilot is open-source and not code-signed** (signing certificates cost money this project doesn't have). Your OS may warn on first launch — this is expected and safe. Here's how to open it:

- **macOS** — Gatekeeper will say the app "cannot be opened because the developer cannot be verified." Right-click (or Control-click) the app in Finder → **Open** → **Open** in the dialog. You only need to do this once. (Or: System Settings → Privacy & Security → "Open Anyway".)
- **Windows** — SmartScreen will show "Windows protected your PC." Click **More info** → **Run anyway**.
- **Linux** — AppImage: `chmod +x Tunnel-Pilot*.AppImage` then run it. `.deb`/`.rpm` install normally.

> Note: this only affects the _installer / first launch_. **Auto-updates are cryptographically signed and verified** (minisign) regardless — that protection is always on.

### Upgrading from v1 (upstream)

Tunnel Pilot v1 (Flutter) and v2 (Tauri) use **incompatible update mechanisms**, so the first hop from v1 to v2 is a **one-time manual download**. After that, all future v2 updates are automatic and signed.

**You will not lose your saved tunnels.** Your configuration lives in the OS app-support directory, _outside_ the app itself, so replacing the app never touches it. On first launch, v2 automatically detects and imports your v1 config, and **passwords are moved into your OS keychain** for you. (No dry-run needed — it just works.)

- **macOS** — Download the v2 `.dmg` and drag **Tunnel Pilot** over `/Applications`, overwriting v1 in place (same app name / location). After first run, if a duplicate "Tunnel Pilot" appears in **System Settings → General → Login Items**, remove the stale one (v1 and v2 register launch-at-login differently).
- **Windows** — v1 shipped as a portable folder with no uninstaller, so **delete your old Tunnel Pilot portable folder** manually, then run the v2 installer. Your config is untouched by this.
- **Linux** — v1 never shipped on Linux, so this is a **fresh install** — nothing to migrate.

> Note: the above automatic v1→v2 import is upstream behaviour. Agent Portal deliberately
> uses its own bundle identifier (`com.brianmoney.agentportal`), so it does **not** pick
> up an installed Tunnel Pilot's config — see [Download](#download).

### CLI / automation (upstream)

_macOS and Linux._ While the app is running it listens on a Unix socket at
`<app config dir>/cli/cli.sock` (`0600`, inside a `0700` directory — only your user can talk
to it). The app binary **is** the CLI, so no extra download is needed:

```bash
tunnel-pilot list
```

**It installs itself.** On first run the app symlinks `tunnel-pilot` into `~/.local/bin`
(or another bin directory it can write to) — no password, no manual step. **Settings** shows where the shim is and lets you install it into
`/usr/local/bin` instead (that one asks for administrator rights), remove it, or turn the
automatic install off. The app never asks for your password on its own: if no directory is
writable, first run does nothing and leaves the choice to you.

From a terminal it is the same thing:

```bash
tunnel-pilot install-cli            # or --system for /usr/local/bin
tunnel-pilot uninstall-cli
```

Both run locally — they do not need the app to be running.

| Command                                                                                                                                 | What it does                                                                                                                                                             |
| --------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `tunnel-pilot list`                                                                                                                     | Every configured forward with its live status                                                                                                                            |
| `tunnel-pilot status <id\|name>`                                                                                                        | One forward: endpoints, status, stats                                                                                                                                    |
| `tunnel-pilot connect <id\|name>`                                                                                                       | Connect and **wait** for `connected` or `error`. Already connected (or connecting)? It reports that and leaves the tunnel alone — add `--force` to tear down and re-dial |
| `tunnel-pilot disconnect <id\|name>`                                                                                                    | Disconnect (waits for teardown)                                                                                                                                          |
| `tunnel-pilot connect-all` / `disconnect-all`                                                                                           | The tray's Start All / Stop All                                                                                                                                          |
| `tunnel-pilot add <name> --ssh user@host[:port] --forward [bind:]lport:host:rport (--identity <key> \| --password \| --password-stdin)` | Create a forward (`--forward` uses `ssh -L` syntax)                                                                                                                      |
| `tunnel-pilot edit <id\|name> [--name …] [--ssh …] [--forward …] [--identity …] [--password] …`                                         | Change a forward (a live one is disconnected first)                                                                                                                      |
| `tunnel-pilot remove <id\|name>`                                                                                                        | Delete a forward and its stored password                                                                                                                                 |
| `tunnel-pilot set-password <id\|name> [--password-stdin]` / `clear-password <id\|name>`                                                 | Store (prompted, echo off) or delete the password                                                                                                                        |
| `tunnel-pilot trust-host-key <id\|name>` / `forget-host-key <id\|name>`                                                                 | Accept a server's changed host key (after verifying it) / drop the pinned key                                                                                            |
| `tunnel-pilot install-cli` / `uninstall-cli`                                                                                            | Add/remove the `tunnel-pilot` symlink on your PATH (local; works with the app closed)                                                                                    |
| `tunnel-pilot version` / `--version` / `help`                                                                                           | CLI + running app versions / this binary's version and edition / usage                                                                                                   |

Flags: `--json`, `--timeout <secs>` (1–300, default 30), `--no-wait`, `--force` (connect
only), `--user` / `--system` (install-cli only), `--socket <path>`. Options go **after** the
subcommand.
A target is a forward **id** (exact) or **name** (case-insensitive, exact); an ambiguous
name is rejected rather than guessed.

```console
$ tunnel-pilot list
STATUS        NAME           LOCAL             REMOTE                  ID
connected     prod-db        127.0.0.1:5432    db.internal:5432        9f3c1a02-…
disconnected  staging-redis  127.0.0.1:6379    redis.internal:6379     1b77e5d4-…

$ tunnel-pilot connect prod-db --json
{"forward":{"id":"9f3c1a02-…","name":"prod-db","status":"connected", …},"waited":true,"timedOut":false}
```

Exit codes — designed for scripts and agents:

| Code | Meaning                                                                                                                   |
| ---- | ------------------------------------------------------------------------------------------------------------------------- |
| 0    | success                                                                                                                   |
| 1    | internal / IO error                                                                                                       |
| 2    | usage error                                                                                                       |
| 3    | Tunnel Pilot is not running (start the app — `open -a "Tunnel Pilot"`; for the server product, `tunnel-pilot-cli daemon`) |
| 4    | target not found, or ambiguous                                                                                            |
| 5    | the operation ended in `error` (e.g. auth failed)                                                                         |
| 6    | timed out waiting for a terminal status                                                                                   |

`install-cli` / `uninstall-cli` never exit `3` (they do not need the app): a refusal — a
development build, or a real file where the symlink should go — exits `2`, a filesystem or
permission failure exits `1`.

`status` exits `0` whenever the query succeeded — read the status from the payload. A
`connect` / `connect-all` that waited exits `5` unless it ends `connected`. A **protocol
mismatch** (a stale `tunnel-pilot` symlink against a newer app) surfaces as exit `4` with an
`unsupported protocol version` message — that text is what distinguishes it from a missing
target.

Variables (shared usernames / passwords, applied on the next connection):

```console
$ tunnel-pilot var set DB_USER deploy                 # plain: use as {{DB_USER}}
$ tunnel-pilot var set DB_PASS --secret               # prompted with echo off
$ tunnel-pilot add prod-db --ssh '{{DB_USER}}@bastion' -L 5432:db.internal:5432 --password-var DB_PASS
$ tunnel-pilot var list
NAME     KIND    VALUE     USED BY
DB_USER  plain   deploy    prod-db
DB_PASS  secret  (stored)  prod-db
```

A secret variable's value follows the password rule below: never in argv, never over the
socket. `var rm` is refused while a tunnel uses the variable; `edit --no-password-var`
switches a tunnel back to its own password.

Notes: the CLI talks to a **running** app (or daemon) and never launches it for you.
Passwords are never accepted as a flag value and never cross the socket: the CLI prompts
(or reads stdin), writes the secret into the keychain — or the `0600` fallback file where no
keychain exists — itself, and only tells the app that a password is now stored. Set
`TUNNEL_PILOT_SOCKET` (both sides, e.g. `$TMPDIR/tunnel-pilot.sock` or
`~/.tunnel-pilot.sock`) if the default socket path is too long for your system's
`sun_path` limit.

### Tunnel Pilot CLI (server, upstream)

_Linux (x86_64, aarch64) and macOS._ `tunnel-pilot-cli` is the same product without a window:
a daemon you manage from the terminal **or from a web UI** — the very interface the desktop
app shows, in your browser. One static binary (no WebKit/GTK), its own config, so it can sit
next to the desktop app on the same machine. Forwards move between the two with backup
export/import.

```bash
curl -fsSL https://kalfian.github.io/tunnel-pilot/cli/install.sh | bash        # sha256-verified
tunnel-pilot-cli web set-password                                              # admin login for the web UI
tunnel-pilot-cli service install --web                   # http://127.0.0.1:1855, starts at boot
tunnel-pilot-cli service install --web --bind 0.0.0.0    # reachable at http://<server-ip>:1855
```

Uninstall with `curl -fsSL https://kalfian.github.io/tunnel-pilot/cli/uninstall.sh | bash`
(add `-s -- --purge` to also delete the config, the admin password and stored passwords).

| Command                                                                                          | What it does                                                                                                     |
| ------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------- |
| `tunnel-pilot-cli daemon [--web [--bind <addr[:port]>]] [--connect-all] [--connect <id\|name>]…` | Run the engine (and the web UI) in the foreground; Ctrl-C / SIGTERM disconnects and exits                        |
| `tunnel-pilot-cli service install [same options]` / `uninstall` / `status`                       | Run it in the background: systemd **user** unit (**system** unit when root) or launchd agent                     |
| `tunnel-pilot-cli web set-password [--password-stdin]` / `web status`                            | Set the web UI admin password (signs every session out) / check it is set                                        |
| `--public-host <name>` / `--trust-proxy`                                                         | Behind a reverse proxy: allow its domain name, and trust its `X-Forwarded-*` headers for the client IP and HTTPS |
| `--allow-root` (`service install` only)                                                          | Accept running in
...[truncated 3905 chars]