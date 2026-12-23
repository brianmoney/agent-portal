# AGENTS.md — Agent Portal

Fork of [kalfian/tunnel-pilot](https://github.com/kalfian/tunnel-pilot) that adds an
agent launcher and in-app web canvas to the tunnel-pilot desktop app.
Read [`PLAN.md`](PLAN.md) first — it is the agreed MVP contract. `CLAUDE.md` and
`spec/AGENTS.md` describe the upstream tunnel-pilot codebase and still apply unless
overridden here.

## Scope and direction

- **Desktop (Windows) is the primary target.** **Android** is a Tauri v2 mobile
  build (`src-tauri/gen/android`, `docs/android.md`) that reuses the Rust core and
  the Svelte UI; the in-app canvas is still desktop-only and Android opens agents
  in the system browser for now. Do not add a browser portal or port
  `tunnel-pilot-cli`'s daemon/web server to Windows or Android.
- **Agent logic is Tauri-free**: CRUD, validation, launch orchestration, tunnel connect
  wait, and HTTP health probe live in `src-tauri/src/ops/agents.rs` (plain Rust, no
  Tauri types). Tauri commands and Svelte components stay thin.
- **No iframes for agent UIs.** The canvas is a native webview (Tauri child webview or
  `WebviewWindow` on desktop; system WebView on Android later), driven through a small
  canvas host contract in the frontend.
- **Stable local port per agent**, always `http://127.0.0.1:<port>` (never `localhost`);
  agent sessions are origin-scoped.
- **Never persist agent tokens/passwords/sign-in links** in config, logs, events or
  backups. Sign-in links are pasted at runtime; WebView profile cookies are the only
  session storage.
- Config compatibility: add `agents` to the existing config document with
  `#[serde(default)]`. The fork uses its own bundle identifier
  `com.brianmoney.agentportal` (config dir `%APPDATA%\com.brianmoney.agentportal`) so
  it can run beside the installed upstream Tunnel Pilot — never change `IDENTIFIER`
  in `cli/mod.rs` or `tauri.conf.json` back to the upstream id; a test pins them
  together.
- Updater endpoint is repointed to this fork; do not restore the upstream endpoint.

## Read order

1. `PLAN.md` (this fork's MVP plan and decisions)
2. `CLAUDE.md` + `spec/AGENTS.md` + `spec/02-ARCHITECTURE.md` (upstream conventions,
   IPC/event catalog, module layout)
3. `spec/04-DATA-MODEL.md` / `spec/05-UI-UX-SPEC.md` when touching config or UI

## Branches and remotes

- `origin` = `https://github.com/brianmoney/agent-portal.git` (our fork)
- `upstream` = `https://github.com/kalfian/tunnel-pilot.git`
- Work on `feat/agent-portal` (branched from `master`, v2.5.0). Keep changes additive
  and upstream-sync friendly; do not commit on `master` unless integrating.
- **Never `git push` from the CLI** (upstream rule); commit locally and let the owner
  push/open the PR.

## Dev commands

Rust is at `%USERPROFILE%\.cargo\bin`; `pnpm install` is already done. On this Windows
machine, dot-source `scripts\cargo-env.ps1` before any cargo/tauri command — it puts
cargo and the project-local NASM (`.tools/nasm-2.16.03`, needed by `russh` ->
`aws-lc-sys`) on PATH, points TEMP/TMP at `..\.build-tmp\agent-portal` (MSVC `lib.exe`
otherwise fails with LNK1104; keep it OUTSIDE the repo because MSVC temp files inside
the Vite watch tree crash the dev server with EBUSY), and disables dev debuginfo
(`CARGO_PROFILE_DEV_DEBUG=false`, otherwise `cl.exe` fails with D8050 on the long
target path).

```powershell
pnpm check                      # svelte-check
pnpm test                       # vitest
pnpm lint
Set-ExecutionPolicy -Scope Process Bypass -Force   # this machine's policy blocks .ps1 dot-sourcing
. .\scripts\cargo-env.ps1
cargo check --manifest-path src-tauri\Cargo.toml   # verified green 2026-12-19
cargo test --manifest-path src-tauri\Cargo.toml
cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings
pnpm tauri dev                  # run desktop app (needs WebView2 + MSVC toolchain)
.\scripts\android-build.ps1     # Android debug APK -> dist-android/ (see docs/android.md)
```

## Environment caveats discovered in the spike

- **Keep the fork uniquely named.** The installed upstream Tunnel Pilot runs
  alongside it (`C:\Users\brian\AppData\Local\Tunnel Pilot\tunnel-pilot.exe`,
  HKCU Run entry "Tunnel Pilot", keychain service `tunnel-pilot`). The fork is
  `agent-portal`: Cargo package + desktop binary `agent-portal.exe`, keyring service
  `agent-portal`, autostart name `Agent Portal`, display strings "Agent Portal",
  bundle/config id `com.brianmoney.agentportal`. Never reuse the upstream process,
  keychain or autostart names; sharing the keychain service/startup entry is what
  made the owner restart Tunnel Pilot after a dev run (fixed 2026-12-20).
- **Tool shells run on a non-interactive window station (`W\D`).** An app launched from
  an agent shell (including via `Start-Process`, `explorer.exe`, or a scheduled task)
  creates windows on a hidden desktop: the main window never shows for the user and
  WebView2 does not start. GUI verification must be done by the user from an interactive
  terminal (`pnpm tauri dev`), or the agent must ask the user to run it and report back.
  Don't debug "window not visible" as an app bug under a tool shell.
- The installed upstream Tunnel Pilot may be running at the same time; it is a different
  process/app id (`com.kalfian.tunnelpilot`, window title "Tunnel Pilot"). Our dev app
  (`com.brianmoney.agentportal`) uses its own config dir `%APPDATA%\com.brianmoney.agentportal`.
- `cargo test` currently exits `0xc0000139` before running tests on this machine
  (unresolved, see PLAN.md §8); `cargo check` and `pnpm tauri dev` are unaffected.

## Conventions that matter for agent work

- Every backend capability: Tauri-free fn in `ops/`, thin `#[tauri::command]` (or
  dispatch entry), typed wrapper in `src/lib/ipc.ts`, type in `src/lib/types.ts` — all
  updated together. Components never call `invoke()` directly.
- Rust `#[serde(rename_all = "camelCase")]`; TS camelCase; strict TS, no `any`; no
  `unwrap()`/`expect()` in production Rust.
- State: Rust `AppState` is authoritative; stores mirror it via events; rehydrate on
  window open.
- Security rules in `CLAUDE.md` §Security are non-negotiable (no secrets in config,
  logs, IPC events, backups; signed updates only).
