<#
.SYNOPSIS
    End-to-end smoke test: generate configurations and validate them with the
    real sing-box binary (sing-box check).

.DESCRIPTION
    The test does not start a tunnel. It proves that:
      1. the generator produces a schema-valid document;
      2. the pinned sing-box build accepts every field the client emits,
         in both proxy and TUN mode.

.PARAMETER Binary
    Path to sing-box.exe. Defaults to the downloaded sidecar.
#>
[CmdletBinding()]
param(
    [string]$Binary = ""
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($Binary)) {
    $Binary = Join-Path (Split-Path -Parent $PSScriptRoot) "apps\desktop\src-tauri\binaries\sing-box-x86_64-pc-windows-msvc.exe"
}

if (-not (Test-Path $Binary)) {
    throw "sing-box binary not found at $Binary. Run scripts/fetch-sing-box.ps1 first."
}

$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$utf8 = New-Object System.Text.UTF8Encoding($false)
$failures = @()

# proxy and tun exercise both inbound shapes and both DNS detours.
foreach ($mode in @("proxy", "tun")) {
    $configFile = Join-Path ([System.IO.Path]::GetTempPath()) ("slapvpn-smoke-" + $mode + "-" + [guid]::NewGuid().ToString("N") + ".json")
    try {
        Push-Location $root
        if ($mode -eq "tun") {
            $config = cargo run --quiet -p vpn-core --example generate_config -- --tun
        }
        else {
            $config = cargo run --quiet -p vpn-core --example generate_config
        }
        Pop-Location

        if ($LASTEXITCODE -ne 0 -or -not $config) {
            throw "config generation failed for mode '$mode'"
        }

        # sing-box rejects a UTF-8 BOM, so write the file without one.
        [System.IO.File]::WriteAllText($configFile, ($config -join [Environment]::NewLine), $utf8)

        & $Binary check -c $configFile
        if ($LASTEXITCODE -ne 0) {
            throw "sing-box rejected the generated configuration ($mode mode)"
        }
        Write-Host "OK: $mode configuration accepted by sing-box"
    }
    catch {
        $failures += ($mode + ": " + $_)
    }
    finally {
        Remove-Item -Force $configFile -ErrorAction SilentlyContinue
    }
}

if ($failures.Count -gt 0) {
    throw ("Smoke test failed: " + ($failures -join [Environment]::NewLine))
}

Write-Host "Smoke test passed for all modes"
