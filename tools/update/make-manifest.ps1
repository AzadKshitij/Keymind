param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Tag = "",
    [Parameter(Mandatory = $true)][string]$Installer,
    [string]$OutFile = "",
    [string]$Repo = "AzadKshitij/Keymind"
)

# Writes keymind-update.json for a release and prints its checksum.
# The manifest points at the installer asset of the GitHub release tag.

$ErrorActionPreference = "Stop"
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version must be X.Y.Z, got '$Version'" }
if (-not $Tag) { $Tag = "v$Version" }
if (-not (Test-Path $Installer)) { throw "Installer not found: $Installer" }
$item = Get-Item $Installer
if (-not $OutFile) { $OutFile = Join-Path $item.DirectoryName "keymind-update.json" }
$outAbs = [IO.Path]::GetFullPath($OutFile)
$outDir = Split-Path -Parent $outAbs
if (-not (Test-Path $outDir)) { New-Item -ItemType Directory -Force $outDir | Out-Null }
$file = $item.Name
$hash = (Get-FileHash $item.FullName -Algorithm SHA256).Hash.ToLower()
$url = "https://github.com/$Repo/releases/download/$Tag/$file"
$notes = "https://github.com/$Repo/releases/tag/$Tag"
$published = [DateTime]::UtcNow.ToString("yyyy-MM-ddTHH:mm:ssZ")
$manifest = [ordered]@{
    schema    = 1
    name      = "Keymind"
    version   = $Version
    tag       = $Tag
    published = $published
    notes_url = $notes
    installer = [ordered]@{
        file   = $file
        url    = $url
        sha256 = $hash
        size   = $item.Length
    }
}
$json = $manifest | ConvertTo-Json -Depth 5
[IO.File]::WriteAllText($outAbs, $json + "`n", (New-Object System.Text.UTF8Encoding($false)))
Write-Host "Manifest: $outAbs"
Write-Host "Version:  $Version"
Write-Host "SHA256:   $hash"
Write-Host "URL:      $url"
Write-Output $outAbs
