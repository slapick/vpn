<#
.SYNOPSIS
    Downloads the pinned sing-box release and installs it as a Tauri sidecar.

.DESCRIPTION
    The binary is GPL-3.0-or-later software and is intentionally *not* committed
    to the repository. It is placed next to the Tauri manifest as
    `binaries/sing-box-x86_64-pc-windows-msvc.exe`, which is the name required by
    `bundle.externalBin` in `tauri.conf.json`.

    The version is pinned so that a build is reproducible and so that the
    generated configuration always matches the sing-box schema it was written
    for (legacy `dns.servers[].address`).

.PARAMETER Version
    sing-box release tag without the leading "v". Defaults to the pinned one.

.PARAMETER Destination
    Directory that receives the executable.

.PARAMETER Force
    Re-download even when the file already exists.

.EXAMPLE
    ./scripts/fetch-sing-box.ps1 -Force
#>
[CmdletBinding()]
param(
    [string]$Version = "1.11.15",
    [string]$Destination = "",
    [switch]$Force
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($Destination)) {
    $Destination = Join-Path (Split-Path -Parent $PSScriptRoot) "apps\desktop\src-tauri\binaries"
}
$ProgressPreference = "SilentlyContinue"

$triple = "x86_64-pc-windows-msvc"
# Tauri resolves `externalBin` by the Rust target triple. A MinGW build
# (`x86_64-pc-windows-gnu`) needs the very same sing-box binary under that
# name, so both are kept in sync.
$aliasTriples = @("x86_64-pc-windows-gnu")
$assetName = "sing-box-$Version-windows-amd64.zip"
$url = "https://github.com/SagerNet/sing-box/releases/download/v$Version/$assetName"
$target = Join-Path $Destination "sing-box-$triple.exe"

function Sync-Aliases {
    param([string]$Source, [string]$Directory)
    foreach ($alias in $aliasTriples) {
        $aliasPath = Join-Path $Directory "sing-box-$alias.exe"
        if ((-not (Test-Path $aliasPath)) -or ((Get-Item $aliasPath).Length -ne (Get-Item $Source).Length)) {
            Copy-Item $Source $aliasPath -Force
            Write-Host "Also installed for $alias -> $aliasPath"
        }
    }
}

if ((Test-Path $target) -and -not $Force) {
    $existing = (& $target version 2>$null | Select-Object -First 1)
    if ($existing -match [regex]::Escape($Version)) {
        Write-Host "sing-box $Version already present at $target"
        Sync-Aliases -Source $target -Directory $Destination
        exit 0
    }
    Write-Host "Existing binary does not match $Version, re-downloading"
}

New-Item -ItemType Directory -Force -Path $Destination | Out-Null
$work = Join-Path ([System.IO.Path]::GetTempPath()) ("sing-box-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$zip = Join-Path $work $assetName

try {
    Write-Host "Downloading $url"
    curl.exe -L --fail --retry 3 --retry-delay 2 -o $zip $url
    if ($LASTEXITCODE -ne 0) {
        throw "download failed with exit code $LASTEXITCODE"
    }

    Expand-Archive -Path $zip -DestinationPath $work -Force
    $binary = Get-ChildItem -Path $work -Recurse -Filter "sing-box.exe" | Select-Object -First 1
    if (-not $binary) {
        throw "sing-box.exe was not found inside $assetName"
    }

    Copy-Item $binary.FullName $target -Force
    $reported = (& $target version | Select-Object -First 1)
    if ($reported -notmatch [regex]::Escape($Version)) {
        throw "unexpected version reported by the binary: $reported"
    }
    Write-Host "Installed $reported -> $target"
    Sync-Aliases -Source $target -Directory $Destination
}
finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
