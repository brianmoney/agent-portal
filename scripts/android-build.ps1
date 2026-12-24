param(
    [ValidateSet("debug", "release")]
    [string]$Profile = "debug",
    # Comma-separated Rust/ABI short names: aarch64, armv7, i686, x86_64.
    # The default builds one ARM64 APK (the usual modern Android phone).
    [string]$Targets = "aarch64"
)

# Build an Android APK locally on Windows.
#
# Tauri CLI builds the Rust .so and then symlinks it into the Gradle project.
# Windows without Developer Mode refuses symlink creation, so when that exact
# failure is detected this script performs the equivalent copy and runs Gradle
# directly (the Rust build already succeeded; Gradle's rust tasks are skipped).
# On machines where the symlink works the normal Tauri CLI path is used.
#
# Usage:
#   Set-ExecutionPolicy -Scope Process Bypass -Force
#   .\scripts\android-build.ps1                     # debug ARM64 APK
#   .\scripts\android-build.ps1 -Profile release    # unsigned release APK
#   .\scripts\android-build.ps1 -Targets aarch64,armv7,x86_64

# Keep going on native stderr (PowerShell 5.1 turns rustup/pnpm progress output
# into error records); every native command's exit code is checked explicitly.
$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'android-env.ps1')

$targetMap = @{
    aarch64 = @{ Triple = 'aarch64-linux-android';     Abi = 'arm64-v8a';   Arch = 'arm64' }
    armv7   = @{ Triple = 'armv7-linux-androideabi';   Abi = 'armeabi-v7a'; Arch = 'arm' }
    i686    = @{ Triple = 'i686-linux-android';        Abi = 'x86';         Arch = 'x86' }
    x86_64  = @{ Triple = 'x86_64-linux-android';      Abi = 'x86_64';      Arch = 'x86_64' }
}
$targetList = @($Targets.Split(',') | ForEach-Object { $_.Trim() } | Where-Object { $_ })
if ($targetList.Count -eq 0) { throw "No targets given" }
foreach ($t in $targetList) {
    if (-not $targetMap.ContainsKey($t)) {
        throw "Unknown target '$t' (use aarch64, armv7, i686, x86_64)"
    }
}

# Rust Android targets (idempotent; rustup is on PATH from cargo-env.ps1).
$triples = @($targetList | ForEach-Object { $targetMap[$_].Triple })
& rustup target add @triples 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) { throw "rustup target add failed" }

$isDebug = $Profile -eq 'debug'
$profileCap = if ($isDebug) { 'Debug' } else { 'Release' }
$profileDir = if ($isDebug) { 'debug' } else { 'release' }
$env:CI = 'true'

$cliArgs = @('tauri', 'android', 'build', '--apk', '--target') + $targetList
if ($isDebug) { $cliArgs += '--debug' }
$logPath = Join-Path $env:TEMP 'agent-portal-android-build.log'
Write-Host "Building Android APK (-Profile $Profile, -Targets $($targetList -join ','))..."
& pnpm @cliArgs 2>&1 | Tee-Object -FilePath $logPath | Select-Object -Last 30
$cliExit = $LASTEXITCODE

$gen = Join-Path $repo 'src-tauri\gen\android'
if ($cliExit -ne 0) {
    $logText = if (Test-Path $logPath) { Get-Content $logPath -Raw } else { '' }
    if ($logText -notmatch 'Creation symbolic link is not allowed') {
        throw "Android build failed (see $logPath)"
    }
    Write-Host "Windows symlink restriction detected: copying the built .so and running Gradle directly..."
    if (-not (Test-Path (Join-Path $gen 'app\tauri.build.gradle.kts'))) {
        throw "Tauri CLI did not generate the Gradle project; cannot continue"
    }

    # CLI failed before injecting resources; write the merged Android config
    # with the same deep-merge the Tauri CLI performs for platform config files.
    $assets = Join-Path $gen 'app\src\main\assets'
    New-Item -ItemType Directory -Force -Path $assets | Out-Null
    & node (Join-Path $PSScriptRoot 'android-merge-config.mjs') `
        (Join-Path $repo 'src-tauri\tauri.conf.json') `
        (Join-Path $repo 'src-tauri\tauri.android.conf.json') `
        (Join-Path $assets 'tauri.conf.json')
    if ($LASTEXITCODE -ne 0) { throw "failed to merge Android tauri config" }

    foreach ($t in $targetList) {
        $info = $targetMap[$t]
        $so = Join-Path $repo "src-tauri\target\$($info.Triple)\$profileDir\libtunnel_pilot_lib.so"
        if (-not (Test-Path $so)) { throw "Rust library missing: $so" }
        $jni = Join-Path $gen "app\src\main\jniLibs\$($info.Abi)"
        New-Item -ItemType Directory -Force -Path $jni | Out-Null
        Copy-Item $so (Join-Path $jni 'libtunnel_pilot_lib.so') -Force
    }

    $abiList = ($targetList | ForEach-Object { $targetMap[$_].Abi }) -join ','
    $archList = ($targetList | ForEach-Object { $targetMap[$_].Arch }) -join ','
    $targetListProp = ($targetList | ForEach-Object { $targetMap[$_].Triple.Split('-')[0] }) -join ','
    $gradleArgs = @(
        "assembleUniversal$profileCap",
        "-PabiList=$abiList", "-ParchList=$archList", "-PtargetList=$targetListProp",
        '-x', "rustBuildUniversal$profileCap"
    )
    foreach ($t in $targetList) {
        $arch = $targetMap[$t].Arch
        $archCap = $arch.Substring(0, 1).ToUpper() + $arch.Substring(1)
        $gradleArgs += @('-x', "rustBuild$archCap$profileCap")
    }
    Push-Location $gen
    try {
        & .\gradlew.bat @gradleArgs --console=plain
        if ($LASTEXITCODE -ne 0) { throw "Gradle build failed" }
    } finally {
        Pop-Location
    }
}

$apk = Get-ChildItem (Join-Path $gen 'app\build\outputs\apk') -Recurse -Filter '*.apk' -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1
if (-not $apk) { throw "No APK found under $gen\app\build\outputs\apk" }

$version = (Get-Content (Join-Path $repo 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json).version
$outDir = Join-Path $repo 'dist-android'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$outName = "AgentPortal-$version-android-$($targetList -join '-')-$Profile.apk"
$outPath = Join-Path $outDir $outName
Copy-Item $apk.FullName $outPath -Force
Write-Host "APK: $outPath"
if (-not $isDebug) {
    Write-Host "Release APK is UNSIGNED unless a signing config was added (see docs/android.md)."
}
