param(
    [string]$Version = "",
    [switch]$SkipTests
)

# Builds all Windows release artifacts locally into dist\:
#   keymind.exe, Keymind-Setup-<version>.exe, keymind-update.json,
#   keymind-v<version>-windows-x64.zip and matching .sha256 files.
# The same script is used by .github/workflows/release.yml.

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
    $tag = "v$Version"
    $dist = Join-Path $root "dist"
    if (-not (Test-Path $dist)) { New-Item -ItemType Directory -Force $dist | Out-Null }

    if (-not $SkipTests) {
        Write-Host "Running tests..."
        cargo test --release --workspace --exclude keymind
        if ($LASTEXITCODE -ne 0) { throw "tests failed" }
        cargo test --release -p keymind --bins
        if ($LASTEXITCODE -ne 0) { throw "keymind tests failed" }
    }

    Write-Host "Building keymind $Version..."
    cargo build --release -p keymind
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    $exe = Join-Path $root "target\release\keymind.exe"
    if (-not (Test-Path $exe)) { throw "missing $exe" }

    # 1. installer (also the in-place updater for older versions)
    $setup = Join-Path $dist "Keymind-Setup-$Version.exe"
    & (Join-Path $PSScriptRoot "..\installer\build-installer.ps1") -Version $Version -Exe $exe -OutFile $setup -SkipBuild
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $setup)) { throw "installer build failed" }

    # 2. portable zip
    $zipName = "keymind-$tag-windows-x64"
    $stage = Join-Path $dist $zipName
    if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
    New-Item -ItemType Directory -Force $stage | Out-Null
    Copy-Item $exe $stage
    foreach ($f in @("LICENSE", "NOTICE", "THIRD_PARTY_LICENSES.md", "README.md")) {
        Copy-Item (Join-Path $root $f) $stage
    }
    $zip = Join-Path $dist "$zipName.zip"
    if (Test-Path $zip) { Remove-Item $zip -Force }
    Compress-Archive -Path $stage -DestinationPath $zip
    Remove-Item $stage -Recurse -Force

    # 3. update manifest
    $manifest = Join-Path $dist "keymind-update.json"
    & (Join-Path $PSScriptRoot "..\update\make-manifest.ps1") -Version $Version -Tag $tag -Installer $setup -OutFile $manifest
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $manifest)) { throw "manifest build failed" }

    # 4. SHA-256 sidecar files (the manifest carries the installer's hash; these cover every asset)
    foreach ($file in @($setup, $zip, $manifest)) {
        $hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
        $line = "$hash  $([IO.Path]::GetFileName($file))`n"
        [IO.File]::WriteAllText("$file.sha256", $line, (New-Object System.Text.ASCIIEncoding))
    }

    Write-Host ""
    Write-Host "Release artifacts in $dist :"
    foreach ($file in @($setup, $zip, $manifest)) {
        $item = Get-Item $file
        Write-Host ("  {0,-42} {1,10} bytes" -f $item.Name, $item.Length)
    }
}
finally {
    Pop-Location
}
