param(
    [string]$OutDir = "dist"
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    $env:CARGO_PROFILE_RELEASE_OPT_LEVEL = "z"
    $env:CARGO_PROFILE_RELEASE_LTO = "thin"
    $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "1"
    $env:CARGO_PROFILE_RELEASE_STRIP = "true"
    $env:CARGO_PROFILE_RELEASE_PANIC = "abort"

    Write-Host "==> Packaging ClaudeForge for Windows (size-optimized)..." -ForegroundColor Cyan
    nsh package --target windows --icon "assets/icon.png" --out $OutDir
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }

    $exe = Join-Path $OutDir "ClaudeForge\ClaudeForge.exe"
    $zip = Join-Path $OutDir "ClaudeForge.zip"
    if (Test-Path $exe) {
        $exeInfo = Get-Item $exe
        Write-Host ("    EXE: {0} ({1:N2} MB)" -f $exeInfo.FullName, ($exeInfo.Length / 1MB)) -ForegroundColor Green
    }
    if (Test-Path $zip) {
        $zipInfo = Get-Item $zip
        Write-Host ("    ZIP: {0} ({1:N2} MB)" -f $zipInfo.FullName, ($zipInfo.Length / 1MB)) -ForegroundColor Green
    }
}
finally {
    Pop-Location
}
