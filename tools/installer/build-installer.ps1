param(
    [string]$Version = "",
    [string]$Exe = "target\release\keymind.exe",
    [string]$OutFile = "",
    [switch]$SkipBuild
)

# Builds the per-user Keymind installer/upgrader with NSIS (makensis).
# Usage:
#   .\tools\installer\build-installer.ps1
#   .\tools\installer\build-installer.ps1 -Version 0.3.0 -SkipBuild
# Output: dist\Keymind-Setup-<version>.exe by default.

$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
Push-Location $root
try {
    if (-not $Version) {
        $cargo = Get-Content (Join-Path $root "Cargo.toml") -Raw
        $m = [regex]::Match($cargo, '(?ms)\[workspace\.package\].*?^\s*version\s*=\s*"([^"]+)"')
        if (-not $m.Success) { throw "Could not read the workspace version from Cargo.toml" }
        $Version = $m.Groups[1].Value
    }
    if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version must be X.Y.Z, got '$Version'" }
    $version4 = "$Version.0"

    if (-not $SkipBuild) {
        Write-Host "Building keymind $Version..."
        cargo build --release -p keymind
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    }
    if (-not (Test-Path $Exe)) { throw "Executable not found: $Exe (build it first or omit -SkipBuild)" }
    $exePath = (Resolve-Path $Exe).Path
    $iconPath = (Resolve-Path (Join-Path $root "assets\icon.ico")).Path
    $script = (Resolve-Path (Join-Path $PSScriptRoot "keymind.nsi")).Path

    if (-not $OutFile) {
        $outFile = Join-Path $root "dist\Keymind-Setup-$Version.exe"
    } elseif (-not [IO.Path]::IsPathRooted($OutFile)) {
        $outFile = Join-Path $root $OutFile
    }
    $outAbs = [IO.Path]::GetFullPath($outFile)
    $outDir = Split-Path -Parent $outAbs
    if (-not (Test-Path $outDir)) { New-Item -ItemType Directory -Force $outDir | Out-Null }
    if (Test-Path $outAbs) { Remove-Item $outAbs -Force }

    $makensis = $null
    if ($env:MAKENSIS -and (Test-Path $env:MAKENSIS)) { $makensis = $env:MAKENSIS }
    if (-not $makensis) {
        $cmd = Get-Command makensis -ErrorAction SilentlyContinue
        if ($cmd) { $makensis = $cmd.Source }
    }
    if (-not $makensis) {
        $candidates = @(
            (Join-Path ${env:ProgramFiles(x86)} "NSIS\makensis.exe"),
            (Join-Path $env:ProgramFiles "NSIS\makensis.exe"),
            "C:\ProgramData\chocolatey\bin\makensis.exe",
            "$env:SystemDrive\Program Files (x86)\NSIS\makensis.exe"
        )
        foreach ($c in $candidates) {
            if ($c -and (Test-Path $c)) { $makensis = $c; break }
        }
    }
    if (-not $makensis) { throw "makensis (NSIS 3) was not found on PATH or in the default install folders. Install NSIS, or set MAKENSIS to makensis.exe." }

    $sizeKb = [math]::Ceiling(((Get-Item $exePath).Length + 400000) / 1024)
    $nsisArgs = @(
        "/V2",
        "/DVERSION=$Version",
        "/DVERSION4=$version4",
        "/DEXE_PATH=$exePath",
        "/DOUTFILE=$outAbs",
        "/DICON_PATH=$iconPath",
        "/DROOT=$root",
        "/DINSTALL_SIZE_KB=$sizeKb",
        $script
    )
    Write-Host "Compiling installer $outAbs..."
    & $makensis @nsisArgs
    if ($LASTEXITCODE -ne 0) { throw "makensis failed with exit code $LASTEXITCODE" }
    if (-not (Test-Path $outAbs)) { throw "Installer was not produced: $outAbs" }

    $hash = (Get-FileHash $outAbs -Algorithm SHA256).Hash.ToLower()
    $length = (Get-Item $outAbs).Length
    Write-Host "Built: $outAbs"
    Write-Host "Size:  $length bytes"
    Write-Host "SHA256: $hash"
    Write-Output $outAbs
}
finally {
    Pop-Location
}
