# Changelog

All notable changes to this project will be documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [2.7.0] - 2026-12-30

### Added
- **Left-menu reorder** — drag agents to reorder them in a group or move them between groups (an explicit **Ungrouped** drop zone appears while dragging a grouped agent), drag group rows to reorder folders, and use `Alt+↑/↓` on a focused agent or group row. Order/membership persist through `assign_agent_group`, `reorder_agents` and `reorder_groups` (the last also in the web UI); moves are announced to screen readers and failures show a toast.
- **Active agent in the title bar** — the window/document title is now `Agent Portal — <active agent>`. On macOS the active agent is centered in the custom title bar; Windows now uses a custom frameless title bar with the app name on the left, the active agent centered, and custom minimize / maximize-restore / close controls (Linux keeps native decorations).
- **Agents in backups** — the existing tunnel backup export/import now carries the Agents list. **Replace** replaces agents with the backup's; **Merge** appends new agents and skips duplicates by id or (case-insensitive) name; group/forward references are validated and remapped against the post-import config (a merge that matches an existing tunnel by natural key keeps the agent linked to it). Malformed agent entries are dropped; backups from older versions without an `agents` section leave current agents untouched on Replace (dangling links cleared). Import toasts report tunnel and agent counts.
- **Left-menu auto-hide setting** — Settings → Appearance → **Auto-hide left menu** (on by default) plus **Wait (seconds)** (default 30, clamped 1–3600). Turning it off stops the rail from auto-collapsing; the manual chevron and clicking a rail item still work.

### Fixed
- **Android 16 KB page-size compatibility** — `libtunnel_pilot_lib.so` now links with 16 KB-aligned LOAD segments so the debug APK installs on Android 15+ devices; CI asserts the alignment.
- **Android Connect never spins forever** — every wait on the agent launch path is bounded.
- **Agent HTTPS probes** — probes use the bundled root certificates, and `*.ts.net` base URLs given as `http://` are upgraded to `https://`.
- **Android sideload helper** — one-shot APK download server for serving the debug APK to a phone.

## [2.6.1] - 2026-12-24

### Added
- **Start Tailscale Serve on connect** (per-connection option) — on tunnel start, Agent Portal ensures `tailscale serve` on the SSH host exposes the agent at `https://<host>.ts.net:<remotePort>` (adopting an existing serve untouched, disconnecting does not stop it), so loopback-bound agents can be opened from the Android app as direct agents with no SSH credentials on the device. The serve URL is shown in the agent config modal.
- **Android APK target** — Tauri v2 mobile build (`com.brianmoney.agentportal`) sharing the Rust core and Svelte UI; agents open in the system browser for now (in-app canvas is future work). Debug APKs via CI artifacts and `scripts\android-build.ps1`.
- **Left-rail auto-hide** — after 30s idle the rail collapses to destination icons (click any icon to re-expand; chevron toggles manually; persisted). Collapsed agents show monogram tiles with group-colour edge and status badge.
- **Boot canvas pre-warm** — previously-ready agents preload hidden at startup; window position/size persistence; working→idle "session finished" desktop notifications.
- **DSH activity watcher** — DSH (like OpenCode) now refines its sidebar dot to working/waiting from the signed-in canvas, not just reachability.

### Fixed
- **Version drift** — the UI displayed `2.5.0` (`src/lib/version.ts`) while binaries were `2.6.0`; also corrects the stale-bundle reload check. All version sites now bump together.
- **Canvas-exec drain** — Tailscale Serve probing no longer discards host output when the SSH channel closes without/late exit-status; operator-denied hosts now fail with the one-time `sudo tailscale set --operator=<user>` guidance.
- **CI gates** — clippy `-D warnings` findings (gui + server), prettier `agentWorkspace.ts`, and a stale URL-validation test expectation (non-loopback http with explicit port is accepted by design).
- **Branding** — remaining user-visible "Tunnel Pilot" strings (backup-import error, CLI not-running/error hints, shim message) now say Agent Portal; the GitHub repository About/description updated accordingly. macOS legs removed from the per-push CI gate (runner capacity; release workflow still builds them).

### Notes
- The `v2.6.0` tag predates the features above; this release is the first to contain them.

## [2.6.0] - 2026-12-21

### Added
- **Agent Portal** — one-click agent launcher on top of the Tunnel Pilot tunnel engine: agents (DSH / OpenCode / web) with native per-agent webview canvases, pairing-link support, shared groups, and live activity dots. See [PLAN.md](PLAN.md).

## [2.5.0] - 2026-11-19

### Added
- **Variables** — Define a username or password once and use it in many tunnels, in both products.
  - A **plain** variable goes into a tunnel's SSH username as `{{NAME}}` (it can be part of a longer name, e.g. `{{USER}}-ro`).
  - A **secret** variable can be a tunnel's password. Its value is kept in the OS keychain (or the `0600` fallback file) and is never shown, returned by the API, sent over the CLI socket or written to a backup.
  - Change a variable once and every tunnel that uses it picks up the new value on its next connection. Connected tunnels show **reconnect to apply**; nothing is disconnected for you.
  - Manage them in **Settings → Variables** (desktop and web UI) or with `var list | var set | var rm`; `add` / `edit` take `--password-var NAME` (and `edit --no-password-var`).
  - A tunnel cannot reference a variable that does not exist, a secret variable cannot be used in a username, and a variable in use cannot be deleted. A tunnel whose variable has no value fails once with a clear message instead of retrying.
  - Backups include plain variables and the names of secret ones (re-enter secret values after restoring on another machine). An imported tunnel never comes with a password variable attached: pick it again after checking the tunnel.
  - **A secret variable is only sent to servers it is allowed on.** The desktop app and the CLI allow a tunnel's server automatically when you save it. In the web UI, anything that would send a secret somewhere new asks you to type it once: a new tunnel with it, switching a tunnel to it, moving a tunnel to another server, or trusting a tunnel's new host key. Wrong values lock that variable out for a while (1 s, doubling up to an hour). A tunnel that sends a secret and has never connected (so its server's key isn't pinned yet) can only make that first connection from the web right after you saved it with the value; otherwise connect it once from the desktop app or the CLI. So a web session that does not know a secret cannot redirect it. Settings → Variables lists each secret's servers and lets you remove one; a server no tunnel uses any more is removed automatically.

### Changed
- `copy_ssh_command` shows the username with its variables filled in, and shell-quotes every part you typed (the `-L` spec, the key path, `user@host`) when it contains characters a shell would interpret; a destination starting with `-` gets `--` first. Previously a key path with a space was double-quoted, which did not stop `$(…)`.
- Backup import gives a fresh id to a tunnel whose id is not a uuid.
- `status` (CLI) now prints how a tunnel authenticates.
- `uninstall.sh --purge` and `cli/uninstall.sh --purge` also delete secret variables from the keychain.

## [2.4.0] - 2026-11-06

### Added
- **SSH host-key pinning** — Both products now verify every SSH server's host key, the way OpenSSH's `known_hosts` does.
  - The first successful connection pins the key, and your `~/.ssh/known_hosts` is honoured (read-only, never modified).
  - If the key later changes, the connection is refused and not retried automatically, and the tunnel shows the pinned and the presented fingerprints. Verify the new fingerprint with the server's administrator, then choose **Trust new key** (desktop / web) or run `trust-host-key <name>` (CLI). `forget-host-key` drops a pin.
  - Existing tunnels pin their key on their next connection.

### Changed
- Changing a tunnel's SSH host or port clears its pinned host key; the new server is pinned on its first connection.

### Fixed
- `tunnel-pilot-cli --version` printed the desktop's command name.
- The README described the no-keychain password fallback as encrypted. It is an owner-only (`0600`) plaintext file.

## [2.3.0] - 2026-11-06

### Added
- **Tunnel Pilot CLI — the server product** — `tunnel-pilot-cli` has the same features as the desktop app in a single binary with no window and no WebKit/GTK, for Linux (x86_64, aarch64; static) and macOS. Install with `curl -fsSL https://kalfian.github.io/tunnel-pilot/cli/install.sh | bash`. The installer refuses a download whose SHA-256 is missing or wrong. The CLI keeps its own config, so it can run next to the desktop app on the same machine.
- **Web UI** — `tunnel-pilot-cli daemon --web` serves the desktop app's interface in the browser, with live updates, on `127.0.0.1:1855` by default. Pass `--bind 0.0.0.0` to reach it by IP. Sign-in is always required: set the admin password with `tunnel-pilot-cli web set-password`.
- **Runs as a service** — `tunnel-pilot-cli service install [--web] [--bind …] [--connect-all]` sets up a systemd unit (user, or system when root) or a launchd agent; `service uninstall` and `service status` manage it.
- **Manage forwards from the terminal** — `add | edit | remove | set-password | clear-password`, in both products. `--forward` takes `ssh -L` syntax. Passwords are prompted with echo off or read with `--password-stdin`; they are never accepted as a flag value.
- **Uninstallers** — `uninstall.sh` (desktop) and `cli/uninstall.sh` (server) remove the app, its service, its launchers and its login item. Your data is kept unless you pass `--purge`, and each uninstaller leaves the other product alone.
- **`--version`** prints the version and which product it is (`desktop` / `cli`), without needing the app.
- **Separate download pages** for the desktop app and for the server CLI.

### Fixed
- The installer no longer reads its "Reinstall anyway?" answer from the piped script when run as `curl … | bash`.

### Security
- The web UI uses argon2id password hashing and in-memory sessions in an `HttpOnly`, `SameSite=Strict` cookie. Changing the password signs everyone out.
- The web server checks a CSRF header and the request origin. It only answers to IP addresses, `localhost` and names you allow with `--public-host`, which blocks DNS rebinding.
- Sign-ins are rate-limited per client. The attempt counts before the password is checked, and only two checks run at once. Slow or stalled connections are dropped. Responses carry a strict Content-Security-Policy.
- TLS is left to a reverse proxy. Use `--trust-proxy` behind one. The daemon and the UI warn when the web UI is reachable over plain HTTP.
- A root service with the web UI is refused unless you pass `--allow-root`, and system units are hardened.
- In both products, changing a forward's SSH host, port or user now deletes its stored password. A forward can no longer be pointed at another server and send it the old password.
- Identity files must be regular files of at most 64 KiB.
- A password still never travels back out — not over the control socket, not over the web API, and not into logs or backups.

## [2.2.0] - 2026-09-11

### Added
- **The CLI installs itself on PATH** — On first launch the app symlinks `tunnel-pilot` into a bin directory that needs no administrator rights (`~/.local/bin`, created if missing), so the terminal command works without any manual `ln -s`. It never raises a password prompt on its own: a location that needs admin rights waits for you to ask.
- **Settings → Command line** — Shows where the command is installed, with Install, Repair and Remove. A location needing administrator rights says so before it asks for your password. A stale link pointing at an old copy of the app offers a repair, and a real file sitting on the name is reported rather than deleted.
- **`tunnel-pilot install-cli` / `uninstall-cli`** — The same thing from a shell, with `--user` and `--system` to pick the location. These work while the app is closed.
- **Setting: install automatically** — On by default; turn it off to manage the command yourself.

### Fixed
- A development build is refused as an install target, so a rebuild can no longer leave a dead command on your PATH. The refusal now applies consistently to the automatic install, the Settings button and the shell command.

## [2.1.0] - 2026-09-10

### Added
- **Terminal / CLI control (macOS, Linux)** — Drive the running app from a shell or an LLM agent: `tunnel-pilot list | status | connect | disconnect | connect-all | disconnect-all | version`, all with `--json`. Talks to the app over a local Unix socket (`<appConfigDir>/cli/cli.sock`, 0700 dir / 0600 socket). Symlink the bundled binary onto your PATH: `sudo ln -sf "/Applications/Tunnel Pilot.app/Contents/MacOS/tunnel-pilot" /usr/local/bin/tunnel-pilot`.
- **Agent-friendly exit codes** — 0 ok · 2 usage · 3 app not running · 4 target not found/ambiguous · 5 connect ended in error · 6 timeout. `connect` waits for a terminal status (default 30s, `--timeout`, `--no-wait`) and is idempotent on an already-connected tunnel; `--force` re-dials.

### Security
- No secret ever crosses the control socket or appears in CLI output; forwards expose only a `hasStoredPassword` flag and there is no password command over the socket.

## [1.4.2] - 2026-06-22

### Fixed
- **Backup Buttons Clickable** — The Export and Import rows now respond to clicks across the entire row, not just on the text/icon.

### Improved
- **Smarter File Picker Defaults** — Export and Import now open in your home folder instead of inheriting `~/.ssh`. The SSH identity-file picker still defaults to `~/.ssh` (and to the home folder on a fresh machine), while letting you browse to any folder.

## [1.4.1] - 2026-06-22

### Improved
- **Monochrome Tray Icon** — Redesigned the menu-bar icon around the app's ring-and-arrow logo as a clean monochrome glyph that adapts to both light and dark menu bars; the active tunnel count now shows as a refined corner badge.

### Fixed
- **Settings Version Label** — Moved the "Tunnel Pilot vX.Y.Z" label to the very bottom of the Settings tab; it previously rendered mid-content between sections.

## [1.4.0] - 2026-06-22

### Added
- **Reorder Tunnels** — Drag tunnels into any order from the Connections list; the order is saved and restored across restarts.
- **New Accent Color** — Refreshed the app, tray icons, and website to a new `#288DCC` brand blue.

### Improved
- **Tray Counter Accuracy** — The tray badge now counts only fully-connected tunnels; a tunnel that's still connecting no longer inflates the count.

### Fixed
- **Tunnel List Stability** — Fixed a rendering exception ("borderRadius on non-uniform border") that spammed the logs while reordering or selecting tunnels, and removed a brief snap-back glitch after dropping a reordered tunnel.

## [1.3.10] - 2026-06-22

### Added
- **SSH Key Picker** — "Browse" now opens directly in `~/.ssh` so hidden key files are reachable, and the identity file path is selection-only to prevent invalid manual entry.

### Improved
- **Refined Desktop UI** — Hover states across rows, toggles, and tabs; removed Material ripple effects for a calmer, native desktop feel.
- **Monospaced Technical Text** — Ports, latency, and timestamps now render in a true monospace font and align in columns.
- **Tray Menu Icons** — Replaced emoji in the tray menu with clean monochrome icons (start, stop, settings, quit, update) matching the native macOS style.
- **Status Color Consistency** — Unified connection status colors with dark-mode-tuned values.

### Fixed
- **Identity File Authentication** — Added the required file-access entitlement so selecting an SSH key no longer fails with an entitlement error.
- **Dark Mode Toggle** — Fixed low-contrast off-state on custom toggles in dark mode.

## [1.3.9] - 2026-06-13

### Fixed
- **Instant Tunnel Usability** — "Connected" status now only fires after SSH authentication completes, eliminating the 10–15s delay where tunnels appeared connected but traffic was rejected.
- **Error Retry in Tray** — Clicking an error-state tunnel now immediately reconnects instead of disconnecting (previously required two clicks to recover).
- **Reconnect Visual Feedback** — UI jumps to "Connecting" (yellow) the moment auto-reconnect fires, instead of remaining red until the SSH attempt begins.
- **Notification Spam** — User-initiated disconnects and in-progress retry attempts are now silent; only final outcomes (connected / all retries exhausted) trigger a notification.
- **Dock Visibility** — Fixed Dock icon not appearing correctly when the window is shown on macOS.

### Improved
- **Tray Error Affordance** — Error-state tunnel items now show "↺ Retry" in the tray menu to clarify that clicking will reconnect, not disconnect.

## [1.3.8] - 2026-05-09

### Fixed
- **Port Conflict Resolution**: Automatically release ports occupied by other active tunnels before connecting, preventing "Address already in use (errno = 48)" errors when switching tunnels on the same port.

## [1.3.7] - 2026-05-09

### Fixed
- **Port Management**: Eliminated "Address already in use" errors by implementing a mandatory port-release wait and a robust retry mechanism (5x) for local socket binding.
- **UI Real-time Sync**: Fixed visual lag where the 'connecting' status (yellow) was not shown immediately in the tray and settings page; UI now provides zero-latency feedback.

### Improved
- **Connection Logic**: Swapped connection order to reserve the local port before initiating SSH handshakes, ensuring faster detection of local port conflicts.

## [1.3.6] - 2026-05-09

### Fixed
- **Manual Disconnect**: Fixed issue where tunnels could get stuck in 'connecting' or 'reconnecting' states; clicking the toggle now reliably forces a disconnect from any active or error state.
- **VPN Detection**: Improved detection of silent connection losses (e.g., when a VPN is disabled) by reducing default heartbeat intervals and ping failure thresholds.

## [1.3.5] - 2026-05-09

### Improved
- **Automated Release**: Triggering a clean automated build and release process.

## [1.3.4] - 2026-05-09

### Improved
- **Compact Tray UI**: Simplified port mapping display by removing the remote host, making the tray menu much narrower and more compact.

## [1.3.3] - 2026-05-09

### Added
- **Mature Port Forwarding**: Significant stability improvements and real-time monitoring of SSH tunnels.
- **Real-time Tunnel Stats**: Live tracking of active connections, uptime, and data throughput (↑Up / ↓Down bytes).
- **Modernized Tray UI**: Redesigned system tray menu with a cleaner layout, intuitive emojis, and native-style colored status icons.

### Fixed
- **UI Redundancy**: Removed duplicate Unicode status indicators in the tray menu.
- **Resilience**: Added robust error handling for corrupted configuration files and fixed potential memory leaks in the SSH lifecycle.

### Improved
- **Performance**: Implemented granular state management (`Selector`) to reduce CPU usage.
- **Tray Experience**: Enhanced port mapping display format and updated bulk action labels.
- **Versioning**: Switched to clean Semantic Versioning (vX.Y.Z) without build metadata.

## [1.2.25] - 2026-05-09

### Added
- **Update Diagnostics**: Detailed error causes and file integrity checks during the update/install process.

### Fixed
- **Stable Update Service**: Comprehensive fixes for update download hangs, memory-efficient sync disk writes, and improved macOS install scripts with rollback support.
- **UI Feedback**: Scrollable error messages and real-time progress for update downloads.

## [1.1.0] - 2026-03-14

### Improved
- **Tray UI**: Initial refinements with native-style status dots and streamlined menu layout.

## [1.0.0] - 2026-03-13

### Added
- **Global Health Monitor**: Near-realtime connection loss detection (3s pings).
- **Optimization**: Significant memory and performance improvements across logging, theme caching, and HTTP clients.

## [0.1.0] - 2026-03-09

### Added
- Initial feature set including multi-platform Tray support (macOS, Windows, Linux).
- Backup & Restore, and Launch at Login functionality.

[1.3.3]: https://github.com/kalfian/tunnel-pilot/releases/tag/v1.3.3
[1.2.25]: https://github.com/kalfian/tunnel-pilot/releases/tag/v1.2.25
[1.1.0]: https://github.com/kalfian/tunnel-pilot/releases/tag/v1.1.0
[1.0.0]: https://github.com/kalfian/tunnel-pilot/releases/tag/v1.0.0
[0.1.0]: https://github.com/kalfian/tunnel-pilot/releases/tag/v0.1.0
