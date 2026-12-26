# Dot-source from the repo root before Android cargo/tauri commands on Windows:
#   . .\scripts\android-env.ps1
#
# Prepares:
# - cargo/tauri env (scripts\cargo-env.ps1);
# - JDK 17, Android SDK and NDK. Uses ANDROID_HOME/JAVA_HOME/NDK_HOME when
#   already set; otherwise looks for the project-local toolchain installed
#   under .tools\android-toolchain (jdk-17 + sdk\cmdline-tools + sdk\ndk\<ver>).

$repo = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'cargo-env.ps1')

$tools = Join-Path $repo '.tools\android-toolchain'

if (-not $env:JAVA_HOME -and (Test-Path (Join-Path $tools 'jdk-17\bin\java.exe'))) {
    $env:JAVA_HOME = Join-Path $tools 'jdk-17'
}
if (-not $env:ANDROID_HOME -and -not $env:ANDROID_SDK_ROOT -and (Test-Path (Join-Path $tools 'sdk\platforms'))) {
    $env:ANDROID_HOME = Join-Path $tools 'sdk'
    $env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
}
if (-not $env:ANDROID_HOME -and $env:ANDROID_SDK_ROOT) {
    $env:ANDROID_HOME = $env:ANDROID_SDK_ROOT
}
if (-not $env:NDK_HOME -and $env:ANDROID_HOME -and (Test-Path (Join-Path $env:ANDROID_HOME 'ndk'))) {
    $ndk = Get-ChildItem (Join-Path $env:ANDROID_HOME 'ndk') -Directory |
        Sort-Object Name -Descending |
        Select-Object -First 1
    if ($ndk) { $env:NDK_HOME = $ndk.FullName }
}

$missing = @()
if (-not $env:JAVA_HOME) { $missing += 'JAVA_HOME (JDK 17)' }
if (-not $env:ANDROID_HOME) { $missing += 'ANDROID_HOME (Android SDK)' }
if (-not $env:NDK_HOME) { $missing += 'NDK_HOME (Android NDK)' }
if ($missing.Count -gt 0) {
    throw "Android toolchain incomplete: missing $($missing -join ', '). Install the project-local toolchain under .tools\android-toolchain or set the variables."
}

$env:ANDROID_NDK_HOME = $env:NDK_HOME
# NDK clang wrappers (aarch64-linux-android24-clang.cmd etc.) must be on PATH:
# cc-rs (aws-lc-sys via russh) and the Rust Android linker need them. The
# Tauri CLI sets this up for `tauri android build`, but a bare cargo build
# for an Android target fails without it. Prepending the toolchain bin is
# idempotent and harmless for desktop commands.
$ndkBin = Join-Path $env:NDK_HOME 'toolchains\llvm\prebuilt\windows-x86_64\bin'
if ((Test-Path $ndkBin) -and ($env:PATH -notlike "*$ndkBin*")) {
    $env:PATH = "$ndkBin;$env:PATH"
}
# Rust's default Android linker is `cc`, which does not exist here; point
# each target at its NDK clang wrapper (API 24 == minSdk). `tauri android
# build` sets these itself, but a plain `cargo build --target
# aarch64-linux-android` needs them. Only set when unset.
$linkerMap = @{
    'AARCH64_LINUX_ANDROID'   = 'aarch64-linux-android24-clang.cmd'
    'ARMV7_LINUX_ANDROIDEABI' = 'armv7-linux-androideabi24-clang.cmd'
    'I686_LINUX_ANDROID'      = 'i686-linux-android24-clang.cmd'
    'X86_64_LINUX_ANDROID'    = 'x86_64-linux-android24-clang.cmd'
}
foreach ($key in $linkerMap.Keys) {
    $var = "CARGO_TARGET_${key}_LINKER"
    if (-not (Get-Variable -Name $var -ValueOnly -ErrorAction SilentlyContinue)) {
        Set-Item -Path "Env:$var" -Value $linkerMap[$key]
    }
}
$env:PATH = "$env:JAVA_HOME\bin;$env:ANDROID_HOME\platform-tools;$env:NDK_HOME;$env:PATH"
Write-Host "Android env ready (JAVA_HOME=$env:JAVA_HOME, ANDROID_HOME=$env:ANDROID_HOME, NDK_HOME=$env:NDK_HOME)"
