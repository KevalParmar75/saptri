<#
.SYNOPSIS
    Install Saptri (single `saptri` command + bundled Obscura browser, no Python required).

.DESCRIPTION
    Supports two modes:
      1. Local source install (default when run inside a repo checkout with Cargo.toml, or with -FromLocal):
         Installs target\release\saptri.exe and .toolchain\obscura\* into
         %LOCALAPPDATA%\Saptri\bin (with Obscura in an obscura\ subfolder) and adds it to User PATH.
      2. GitHub Release install (defaults to KevalParmar75/saptri, or override with -Repo / $env:SAPTRI_REPO):
         Downloads the all-in-one OS archive + SHA256SUMS, verifies the checksum, extracts into
         %LOCALAPPDATA%\Saptri\bin, and adds it to User PATH.
#>
param(
    [string]$Version = "latest",
    [string]$Repo = $env:SAPTRI_REPO,
    [string]$InstallDir = $(if ($env:SAPTRI_INSTALL_DIR) { $env:SAPTRI_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "Saptri\bin" }),
    [switch]$FromLocal,
    [switch]$SkipBuild,
    [switch]$SkipPython
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

function Ensure-UserPathEntry {
    param([string]$Dir)

    $normalized = $Dir.TrimEnd('\', '/')
    $currentUserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $entries = @()
    if (-not [string]::IsNullOrWhiteSpace($currentUserPath)) {
        $entries = $currentUserPath -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
    }

    $alreadyInUser = $entries | Where-Object { $_.TrimEnd('\', '/') -ieq $normalized }
    if (-not $alreadyInUser) {
        $updated = ($entries + $normalized) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $updated, "User")
        Write-Output "Added $normalized to User PATH."
    } else {
        Write-Output "User PATH already contains $normalized."
    }

    $procEntries = $env:Path -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
    if (-not ($procEntries | Where-Object { $_.TrimEnd('\', '/') -ieq $normalized })) {
        $env:Path = "$normalized;$env:Path"
    }
}

$RepoRoot = if ($PSScriptRoot) { $PSScriptRoot } else { (Get-Location).Path }
$HasLocalRepo = (Test-Path (Join-Path $RepoRoot "Cargo.toml")) -and (Test-Path (Join-Path $RepoRoot "crates\cli\Cargo.toml"))

if ($FromLocal -or ($HasLocalRepo -and [string]::IsNullOrWhiteSpace($Repo))) {
    if (-not $HasLocalRepo) {
        throw "Local install requested, but Cargo.toml was not found in '$RepoRoot'."
    }

    $ReleaseExe = Join-Path $RepoRoot "target\release\saptri.exe"
    if (-not $SkipBuild -or -not (Test-Path $ReleaseExe)) {
        Write-Output "Building release binary (saptri.exe)..."
        $CargoScript = Join-Path $RepoRoot "scripts\cargo.ps1"
        if (Test-Path $CargoScript) {
            & powershell -ExecutionPolicy Bypass -File $CargoScript build --release --bin saptri
        } else {
            & cargo build --release --bin saptri
        }
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release --bin saptri failed with exit code $LASTEXITCODE"
        }
    }
    if (-not (Test-Path $ReleaseExe)) {
        throw "Expected release binary not found at $ReleaseExe"
    }

    $LocalObscuraDir = Join-Path $RepoRoot ".toolchain\obscura"
    $LocalObscuraExe = Join-Path $LocalObscuraDir "obscura.exe"
    if (-not (Test-Path $LocalObscuraExe)) {
        $ObscuraInstaller = Join-Path $RepoRoot "scripts\install-obscura.ps1"
        if (Test-Path $ObscuraInstaller) {
            Write-Output "Fetching bundled Obscura browser runtime..."
            & powershell -ExecutionPolicy Bypass -File $ObscuraInstaller
            if ($LASTEXITCODE -ne 0) {
                throw "Failed installing Obscura via $ObscuraInstaller"
            }
        }
    }

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    $TargetExe = Join-Path $InstallDir "saptri.exe"
    Copy-Item -Path $ReleaseExe -Destination $TargetExe -Force

    if (Test-Path $LocalObscuraDir) {
        $TargetObscuraDir = Join-Path $InstallDir "obscura"
        New-Item -ItemType Directory -Force -Path $TargetObscuraDir | Out-Null
        Get-ChildItem -Path $LocalObscuraDir -File | Where-Object {
            $_.Name -notin @("SHA256SUMS") -and $_.Extension -ne ".zip"
        } | ForEach-Object {
            Copy-Item -Path $_.FullName -Destination (Join-Path $TargetObscuraDir $_.Name) -Force
        }
        Write-Output "Installed Obscura runtime into $TargetObscuraDir"
    } else {
        Write-Warning "Local .toolchain\obscura directory not found; JS SPA/anti-bot escalation will be disabled until Obscura is installed."
    }

    if (-not $SkipPython) {
        $ReportWorkerDir = Join-Path $RepoRoot "workers\report"
        $ScraplingWorkerDir = Join-Path $RepoRoot "workers\scrapling"
        if ((Test-Path $ReportWorkerDir) -or (Test-Path $ScraplingWorkerDir)) {
            $TargetWorkersDir = Join-Path $InstallDir "workers"
            New-Item -ItemType Directory -Force -Path $TargetWorkersDir | Out-Null
            if (Test-Path $ReportWorkerDir) {
                $DstReport = Join-Path $TargetWorkersDir "report"
                New-Item -ItemType Directory -Force -Path $DstReport | Out-Null
                Copy-Item -Path (Join-Path $ReportWorkerDir "worker.py") -Destination (Join-Path $DstReport "worker.py") -Force
                Copy-Item -Path (Join-Path $ReportWorkerDir "requirements.txt") -Destination (Join-Path $DstReport "requirements.txt") -Force
            }
            if (Test-Path $ScraplingWorkerDir) {
                $DstScrapling = Join-Path $TargetWorkersDir "scrapling"
                New-Item -ItemType Directory -Force -Path $DstScrapling | Out-Null
                Copy-Item -Path (Join-Path $ScraplingWorkerDir "worker.py") -Destination (Join-Path $DstScrapling "worker.py") -Force
                Copy-Item -Path (Join-Path $ScraplingWorkerDir "requirements.txt") -Destination (Join-Path $DstScrapling "requirements.txt") -Force
            }

            $PythonCmd = $null
            if (Get-Command py -ErrorAction SilentlyContinue) {
                $PythonCmd = @("py", "-3")
            } elseif (Get-Command python -ErrorAction SilentlyContinue) {
                $PythonCmd = @("python")
            }

            if ($PythonCmd) {
                $TargetVenv = Join-Path $InstallDir ".venv"
                $VenvPy = Join-Path $TargetVenv "Scripts\python.exe"
                if (-not (Test-Path $VenvPy)) {
                    Write-Output "Creating Python virtual environment in $TargetVenv..."
                    $Exe = $PythonCmd[0]
                    $BaseArgs = if ($PythonCmd.Count -gt 1) { $PythonCmd[1..($PythonCmd.Count - 1)] } else { @() }
                    & $Exe @BaseArgs -m venv $TargetVenv
                    if ($LASTEXITCODE -ne 0) {
                        Write-Warning "Failed creating .venv; core Saptri still works, but PDF/DOCX/Scrapling workers require Python venv."
                    }
                }
                if (Test-Path $VenvPy) {
                    $ReqFiles = @(
                        (Join-Path $TargetWorkersDir "report\requirements.txt"),
                        (Join-Path $TargetWorkersDir "scrapling\requirements.txt")
                    ) | Where-Object { Test-Path $_ }
                    foreach ($Req in $ReqFiles) {
                        Write-Output "Installing Python worker dependencies from $Req..."
                        & $VenvPy -m pip install -r $Req
                        if ($LASTEXITCODE -ne 0) {
                            Write-Warning "pip install failed for $Req (exit code $LASTEXITCODE)."
                        }
                    }
                    $HasSystemEdge = (Test-Path "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe") -or (Test-Path "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe")
                    $HasSystemChrome = (Test-Path "$env:ProgramFiles\Google\Chrome\Application\chrome.exe") -or (Test-Path "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe")
                    if (-not $HasSystemEdge -and -not $HasSystemChrome) {
                        Write-Output "No system Edge/Chrome detected; installing Playwright Chromium..."
                        & $VenvPy -m playwright install chromium
                    }
                }
            } else {
                Write-Warning "Python 3 not found on PATH. Core Saptri (chat, search, subagents, Markdown reports) will work normally; install Python 3 and re-run install.ps1 to enable PDF/DOCX/chart reports and Scrapling."
            }
        }
    }
} else {
    $TargetRepo = if ([string]::IsNullOrWhiteSpace($Repo)) { "KevalParmar75/saptri" } else { $Repo }

    $Arch = if ([Environment]::Is64BitOperatingSystem) {
        if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "aarch64" } else { "x86_64" }
    } else {
        throw "32-bit Windows is not supported."
    }
    $TargetTriple = "$Arch-pc-windows-msvc"
    $AssetName = "saptri-$TargetTriple.zip"

    $BaseUrl = if ($Version -eq "latest") {
        "https://github.com/$TargetRepo/releases/latest/download"
    } else {
        "https://github.com/$TargetRepo/releases/download/$Version"
    }

    $TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("saptri-install-" + [Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

    try {
        $ZipPath = Join-Path $TempDir $AssetName
        $SumsPath = Join-Path $TempDir "SHA256SUMS"
        Write-Output "Downloading $AssetName from $TargetRepo ($Version)..."
        Invoke-WebRequest -Uri "$BaseUrl/$AssetName" -OutFile $ZipPath -Headers @{ "User-Agent" = "Saptri-Installer" }
        Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS" -OutFile $SumsPath -Headers @{ "User-Agent" = "Saptri-Installer" }

        $ExpectedLine = Get-Content $SumsPath | Where-Object { $_ -match [Regex]::Escape($AssetName) } | Select-Object -First 1
        if (-not $ExpectedLine) {
            throw "Could not find checksum entry for $AssetName in SHA256SUMS."
        }
        $Expected = ($ExpectedLine -split '\s+')[0].Trim().ToLower()
        $Actual = (Get-FileHash $ZipPath -Algorithm SHA256).Hash.ToLower()
        if ($Expected -ne $Actual) {
            throw "SHA256 mismatch for $AssetName (expected $Expected, got $Actual)."
        }

        $ExtractDir = Join-Path $TempDir "extracted"
        Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force

        $FoundExe = Get-ChildItem -Path $ExtractDir -Filter "saptri.exe" -Recurse | Select-Object -First 1
        if (-not $FoundExe) {
            throw "Archive $AssetName did not contain saptri.exe."
        }
        $PayloadRoot = $FoundExe.Directory.FullName

        New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
        Copy-Item -Path $FoundExe.FullName -Destination (Join-Path $InstallDir "saptri.exe") -Force

        $ExtractedObscura = Join-Path $PayloadRoot "obscura"
        if (Test-Path $ExtractedObscura) {
            $TargetObscuraDir = Join-Path $InstallDir "obscura"
            New-Item -ItemType Directory -Force -Path $TargetObscuraDir | Out-Null
            Copy-Item -Path (Join-Path $ExtractedObscura "*") -Destination $TargetObscuraDir -Recurse -Force
        }
    } finally {
        Remove-Item -Path $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

Ensure-UserPathEntry -Dir $InstallDir

Write-Output ""
& (Join-Path $InstallDir "saptri.exe") doctor
Write-Output ""
Write-Output "Done! Open a new terminal (or run 'saptri' here) in any directory to start Saptri."
