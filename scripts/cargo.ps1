$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$env:RUSTUP_HOME = Join-Path $RepoRoot ".toolchain\rustup"
$env:CARGO_HOME = Join-Path $RepoRoot ".toolchain\cargo"
$CargoBin = Join-Path $env:CARGO_HOME "bin"
$MingwBin = Join-Path $RepoRoot ".toolchain\mingw64\bin"

if (Test-Path $MingwBin) {
    $env:PATH = "$MingwBin;$env:PATH"
}
if (Test-Path $CargoBin) {
    $env:PATH = "$CargoBin;$env:PATH"
}

& cargo @args
exit $LASTEXITCODE
