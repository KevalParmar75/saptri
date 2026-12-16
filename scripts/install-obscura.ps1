param(
    [string]$Version = "v0.2.9",
    [switch]$Force
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$ObscuraDir = Join-Path $RepoRoot ".toolchain\obscura"
$ObscuraExe = Join-Path $ObscuraDir "obscura.exe"

if ((Test-Path $ObscuraExe) -and -not $Force) {
    Write-Output "Obscura already installed at $ObscuraExe"
    & $ObscuraExe --version
    exit 0
}

New-Item -ItemType Directory -Force -Path $ObscuraDir | Out-Null

$AssetName = "obscura-x86_64-windows-stealth.zip"
$BaseUrl = "https://github.com/h4ckf0r0day/obscura/releases/download/$Version"
$ZipPath = Join-Path $ObscuraDir $AssetName
$SumsPath = Join-Path $ObscuraDir "SHA256SUMS"

Write-Output "Downloading $AssetName ($Version) into $ObscuraDir..."
Invoke-WebRequest -Uri "$BaseUrl/$AssetName" -OutFile $ZipPath -Headers @{ "User-Agent" = "Saptri-Setup" }
Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS" -OutFile $SumsPath -Headers @{ "User-Agent" = "Saptri-Setup" }

$ExpectedLine = Get-Content $SumsPath | Select-String $AssetName | Select-Object -First 1
if (-not $ExpectedLine) {
    throw "Could not find $AssetName in SHA256SUMS"
}
$Expected = $ExpectedLine.ToString().Split()[0].Trim().ToLower()
$Actual = (Get-FileHash $ZipPath -Algorithm SHA256).Hash.ToLower()
if ($Expected -ne $Actual) {
    Remove-Item $ZipPath -Force -ErrorAction SilentlyContinue
    throw "SHA256 checksum mismatch for $AssetName (expected $Expected, got $Actual)"
}

Expand-Archive -Path $ZipPath -DestinationPath $ObscuraDir -Force
Remove-Item $ZipPath -Force

Write-Output "Verified and installed Obscura to $ObscuraExe"
& $ObscuraExe --version
