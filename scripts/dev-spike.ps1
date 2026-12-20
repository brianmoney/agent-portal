# Runs the step-0 canvas spike: starts the dummy test agent on 127.0.0.1:43181
# and launches the desktop app (with Vite) in this same terminal.
#
#   . .\scripts\cargo-env.ps1     # once per shell (needs Bypass execution policy)
#   .\scripts\dev-spike.ps1
#
# The app window is titled "Agent Portal" (look in the taskbar). In its Agents
# tab open http://127.0.0.1:43181/ , then http://127.0.0.1:43181/login.
# Request log: %TEMP%\agent-portal-dummy.log
param(
    [switch]$NoDummy
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo

$node = (Get-Command node -ErrorAction Stop).Source
$dummy = $null
if (-not $NoDummy) {
    $dummy = Start-Process -FilePath $node -ArgumentList (Join-Path $repo "scripts\spike-dummy.mjs") `
        -WorkingDirectory $repo -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 800
    if ($dummy.HasExited) {
        Write-Warning "dummy agent failed to start on 127.0.0.1:43181 (port busy?) - continuing without it"
        $dummy = $null
    } else {
        Write-Host "dummy agent running on http://127.0.0.1:43181 (pid $($dummy.Id))"
    }
}

try {
    & pnpm tauri dev
} finally {
    if ($dummy -and -not $dummy.HasExited) {
        Stop-Process -Id $dummy.Id -Force -ErrorAction SilentlyContinue
    }
}
