# Dot-source from the repo root before cargo/tauri commands:
#   . .\scripts\cargo-env.ps1
#
# Works around this Windows machine's build quirks:
# - rustc/cargo are not on PATH in non-login shells;
# - russh -> aws-lc-sys needs NASM, kept project-local in .tools/nasm-*;
# - MSVC cl.exe fails with D8050 when emitting debug records for the long
#   target paths, so dev builds disable debug info via CARGO_PROFILE_DEV_DEBUG;
# - MSVC lib.exe gets LNK1104 writing its temp response files into the user
#   TEMP, so TEMP/TMP point at a project-local .build-tmp instead.

$repo = Split-Path -Parent $PSScriptRoot

$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
$nasmDir = Join-Path $repo '.tools\nasm-2.16.03'
$env:PATH = "$cargoBin;$nasmDir;$env:PATH"

$tmp = Join-Path $repo '.build-tmp'
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
$env:TEMP = $tmp
$env:TMP = $tmp

$env:CARGO_PROFILE_DEV_DEBUG = 'false'

Write-Host "cargo/tauri env ready (TEMP=$tmp, debuginfo off)"
