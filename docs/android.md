# Android APK

Agent Portal now has a Tauri v2 Android target (`src-tauri/gen/android`). It
shares the Rust core (config, SSH tunnels, `ops::agents` launch orchestration,
health/activity probes) and the Svelte UI. The desktop child-webview canvas,
system tray, launch-at-login, self-updater and CLI shim remain desktop-only.

On Android:
- clicking an agent runs `prepare_agent` and opens its URL in the system browser
  through `tauri-plugin-opener` (an Android Intent); the in-app canvas is not
  built yet (see `PLAN.md` §9);
- SSH passwords fall back to the 0600 secrets file when no OS keychain is
  available (the UI shows the existing warning). Android Keystore is still a
  future task;
- Recommended path for loopback-bound agents: enable **Start Tailscale
  Serve on connect** on the connection (desktop). On tunnel start Portal
  ensures `tailscale serve` on the host points
  `https://<host>.ts.net:<agentPort>` at the agent's loopback port (adopting
  an existing serve untouched), and the serve keeps running after
  disconnect. On the phone, add that agent as a **direct** agent
  (`https://<host>.ts.net:<agentPort>`, no forward) — no SSH credentials on
  the device, just the official Tailscale app signed in. See `PLAN.md` §9b;
- the release manifest allows cleartext HTTP only for `127.0.0.1` / `localhost`
  (`gen/android/app/src/main/res/xml/network_security_config.xml`); tailnet
  agent bases stay HTTPS;
- `tauri.android.conf.json` makes the main window visible on Android while the
  desktop window keeps its hidden-until-shown tray boot.

## 16 KB page-size compatibility

Android 15+ devices can boot with a 16 KB page size; they only load
native libraries whose ELF `LOAD` segments are 16 KB-aligned and whose
APK zip entries are 16 KB-aligned. Older builds failed the check on
such devices ("This app isn't 16 KB compatible. ELF alignment check
failed") even though they ran fine on 4 KB phones.

The fix is one linker flag, scoped to Android targets in
`.cargo/config.toml`:

```toml
[target.aarch64-linux-android]
rustflags = ["-C", "link-arg=-Wl,-z,max-page-size=16384"]
```

(the same for `armv7-linux-androideabi`, `i686-linux-android` and
`x86_64-linux-android`). The resulting `libtunnel_pilot_lib.so` has
`0x4000`-aligned LOAD segments and still loads on 4 KB devices; no NDK
upgrade is needed (NDK 27.3 already supports `-z max-page-size=16384`,
as does the AGP 8.11 zipalign used at packaging — verified with
`zipalign -P 16 -c`).

Verify any APK before sideloading:

```powershell
# ELF: every LOAD line must end in 0x4000 (not 0x1000)
& "$env:NDK_HOME\toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-readelf.exe" `
  -l src-tauri\target\aarch64-linux-android\debug\libtunnel_pilot_lib.so

# Zip: stored .so entry must report OK under 16 KB page alignment
& "$env:ANDROID_HOME\build-tools\36.0.0\zipalign.exe" -P 16 -c -v 4 `
  dist-android\<apk>
```

CI (`.github/workflows/android-build.yml`) asserts the ELF alignment
after every build.

## Prerequisites

- JDK 17
- Android SDK: `platforms;android-36`, `build-tools;36.0.0`,
  `platform-tools`, `ndk;27.3.13750724`
- Rust Android targets: `aarch64-linux-android` (default), plus
  `armv7-linux-androideabi` / `i686-linux-android` / `x86_64-linux-android`
  when building additional ABIs
- Node + pnpm dependencies (`pnpm install`)

### Windows (this machine)

The toolchain lives under `.tools\android-toolchain` (gitignored):
`jdk-17`, `sdk\cmdline-tools\latest`, `sdk\platforms\android-36`,
`sdk\build-tools\36.0.0`, `sdk\ndk\27.3.13750724`.

```powershell
Set-ExecutionPolicy -Scope Process Bypass -Force
.\scripts\android-build.ps1                     # debug ARM64 APK
.\scripts\android-build.ps1 -Profile release    # unsigned release APK
.\scripts\android-build.ps1 -Targets aarch64,armv7,x86_64
```

`scripts\android-build.ps1` dot-sources `scripts\android-env.ps1`, builds the
frontend + Rust through `pnpm tauri android build --apk`, and works around
Windows without Developer Mode: Tauri's cargo-mobile2 tries to symlink the
`.so` into `jniLibs`; that is refused without `SeCreateSymbolicLinkPrivilege`,
so the script copies the built `.so` into `jniLibs`, writes the merged Android
`tauri.conf.json` resource and runs `gradlew assembleUniversal<Profile>` with
the Rust Gradle tasks excluded. On machines where symlinking is allowed the
normal Tauri CLI path produces the APK directly.

Output: `dist-android/AgentPortal-<version>-android-<abis>-<profile>.apk`
(the raw Gradle output stays under
`src-tauri/gen/android/app/build/outputs/apk/universal/<profile>/`).

### Linux / CI

```bash
export JAVA_HOME=...                 # JDK 17
export ANDROID_HOME=...              # SDK with platform 36 + build-tools 36 + NDK 27.3.13750724
export NDK_HOME="$ANDROID_HOME/ndk/27.3.13750724"
pnpm tauri android build --apk --debug --target aarch64
```

`.github/workflows/android-build.yml` runs this on `ubuntu-latest` and uploads
the debug APK as the `agent-portal-android-debug-apk` artifact.

## Signing a release APK

`--profile release` builds an APK that is unsigned unless a signing config is
provided. `src-tauri/gen/android/app/build.gradle.kts` reads an optional
`src-tauri/gen/android/key.properties` (gitignored) and signs the release build
when present:

```properties
storeFile=C:\\path\\outside\\the\\repo\\agent-portal-release.jks
storePassword=...
keyAlias=agent-portal
keyPassword=...
```

Create the keystore **outside the repo** (e.g. with Android Studio or `keytool
-genkeypair`) and back it up: every future release must use the same key to
update the installed app. Never commit keystore files or passwords.

## What still needs a device/emulator test

The APK builds and packages, but the Android UI/runtime still needs an
interactive check on a phone or emulator: TauriActivity startup, loopback
cleartext, the opener Intent, notification permission, and tunnel persistence
in the background (foreground service is a later task).
