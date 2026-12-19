# AGENTS.md — Agent Portal

Fork of [kalfian/tunnel-pilot](https://github.com/kalfian/tunnel-pilot) that adds an
agent launcher and in-app web canvas to the tunnel-pilot desktop app.
Read [`PLAN.md`](PLAN.md) first — it is the agreed MVP contract. `CLAUDE.md` and
`spec/AGENTS.md` describe the upstream tunnel-pilot codebase and still apply unless
overridden here.

## Scope and direction

- **Desktop only** for the MVP (this Windows machine). **Android is a future native
  app** that reuses the Rust core; do not add a browser portal or port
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
  `#[serde(default)]`; keep the upstream bundle identifier for the MVP.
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
`aws-lc-sys`) on PATH, points TEMP/TMP at `.build-tmp` (MSVC `lib.exe` otherwise fails
with LNK1104), and disables dev debuginfo (`CARGO_PROFILE_DEV_DEBUG=false`, otherwise
`cl.exe` fails with D8050 on the long target path).

```powershell
pnpm check                      # svelte-check
pnpm test                       # vitest
pnpm lint
. .\scripts\cargo-env.ps1
cargo check --manifest-path src-tauri\Cargo.toml   # verified green 2026-12-19
cargo test --manifest-path src-tauri\Cargo.toml
cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings
pnpm tauri dev                  # run desktop app (needs WebView2 + MSVC toolchain)
```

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
