param(
    [string]$OutDir = "dist",
    [string]$Target = "x86_64-pc-windows-msvc",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$DistRoot = Join-Path $RepoRoot $OutDir
$StageDir = Join-Path $DistRoot "saptri-$Target"
$ZipPath = Join-Path $DistRoot "saptri-$Target.zip"

$ReleaseExe = Join-Path $RepoRoot "target\release\saptri.exe"
if (-not $SkipBuild -or -not (Test-Path $ReleaseExe)) {
    $CargoScript = Join-Path $RepoRoot "scripts\cargo.ps1"
    if (Test-Path $CargoScript) {
        & powershell -ExecutionPolicy Bypass -File $CargoScript build --release --bin saptri
    } else {
        & cargo build --release --bin saptri
    }
    if ($LASTEXITCODE -ne 0) {
        throw "Build failed with exit code $LASTEXITCODE"
    }
}

$ObscuraDir = Join-Path $RepoRoot ".toolchain\obscura"
if (-not (Test-Path (Join-Path $ObscuraDir "obscura.exe"))) {
    & powershell -ExecutionPolicy Bypass -File (Join-Path $RepoRoot "scripts\install-obscura.ps1")
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to install Obscura before packaging"
    }
}

if (Test-Path $StageDir) { Remove-Item -Path $StageDir -Recurse -Force }
if (Test-Path $ZipPath) { Remove-Item -Path $ZipPath -Force }
New-Item -ItemType Directory -Force -Path (Join-Path $StageDir "obscura") | Out-Null

Copy-Item -Path $ReleaseExe -Destination (Join-Path $StageDir "saptri.exe") -Force
Get-ChildItem -Path $ObscuraDir -File | Where-Object {
    $_.Name -notin @("SHA256SUMS") -and $_.Extension -ne ".zip"
} | ForEach-Object {
    Copy-Item -Path $_.FullName -Destination (Join-Path $StageDir ("obscura\" + $_.Name)) -Force
}

Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -Force
$Hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLower()
$SumEntry = "$Hash  saptri-$Target.zip"
Set-Content -Path (Join-Path $DistRoot "SHA256SUMS") -Value $SumEntry -Encoding Ascii

Remove-Item -Path $StageDir -Recurse -Force
Write-Output "Created all-in-one archive: $ZipPath"
Write-Output "SHA256SUMS: $SumEntry"
