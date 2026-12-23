# Builds the signed installer and latest.json (read by the in-app updater).
param([string]$Notes = '', [string]$KeyPath = "$env:USERPROFILE\.tauri\multi-agent-studio.key")
$ErrorActionPreference = 'Stop'

$root = Split-Path $PSScriptRoot
if (-not (Test-Path $KeyPath)) { throw "Signing key not found: $KeyPath" }
$env:TAURI_SIGNING_PRIVATE_KEY = $KeyPath

Push-Location "$root\crates\app-tauri"
try { & "$root\ui\node_modules\.bin\tauri.cmd" build --ci --bundles nsis } finally { Pop-Location }
if ($LASTEXITCODE -ne 0) { throw "tauri build failed ($LASTEXITCODE)" }

$version = (Get-Content "$root\crates\app-tauri\tauri.conf.json" -Raw -Encoding UTF8 | ConvertFrom-Json).version
$setup = "$root\target\release\bundle\nsis\Multi-Agent Studio_${version}_x64-setup.exe"
$name = "Multi-Agent-Studio_${version}_x64-setup.exe"
$out = "$root\target\release\bundle\publish"
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item $setup "$out\$name" -Force

$latest = [ordered]@{
  version   = $version
  notes     = $Notes
  platforms = @{
    'windows-x86_64' = @{
      signature = [IO.File]::ReadAllText("$setup.sig").Trim()
      url       = "https://github.com/Hungsilver/multi-agent-studio/releases/download/v$version/$name"
    }
  }
}
# No BOM: the updater's JSON parser rejects it.
[IO.File]::WriteAllText("$out\latest.json", ($latest | ConvertTo-Json -Depth 5))
Write-Host "Upload to release v${version}: $out"
