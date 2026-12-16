# Installation

Saptri installs as a standalone `saptri` binary alongside a co-located `obscura/` browser folder (for JavaScript SPA rendering and anti-bot fallback), with **no Python or virtual environment required**.

## Windows (From Source Checkout)

From the repository root:

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1 -FromLocal
```

What this does:
1. Builds `target\release\saptri.exe` via `scripts\cargo.ps1` (pass `-SkipBuild` if already built).
2. Copies `saptri.exe` to `%LOCALAPPDATA%\Saptri\bin\saptri.exe`.
3. Copies `.toolchain\obscura\*` (`obscura.exe`, `obscura-worker.exe`, and Visual C++ runtime DLLs) into `%LOCALAPPDATA%\Saptri\bin\obscura\` (fetching Obscura via `scripts\install-obscura.ps1` first if missing).
4. Appends `%LOCALAPPDATA%\Saptri\bin` to your User `PATH`.
5. Runs `saptri doctor` to verify the installation.

> [!NOTE]
> Open a **new** terminal window (or refresh `$env:Path` in your current PowerShell tab) for `saptri` to resolve on `PATH`:
> ```powershell
> $env:Path = [Environment]::GetEnvironmentVariable("Path","User") + ";" + [Environment]::GetEnvironmentVariable("Path","Machine")
> ```

## Windows (From GitHub Release — Once Published)

Once releases are published on [KevalParmar75/saptri](https://github.com/KevalParmar75/saptri):

```powershell
irm https://raw.githubusercontent.com/KevalParmar75/saptri/main/install.ps1 | iex
```

This downloads `saptri-<arch>-pc-windows-msvc.zip` + `SHA256SUMS`, verifies the SHA-256 checksum, extracts `saptri.exe` + `obscura\`, updates User `PATH`, and runs `saptri doctor`.

## macOS & Linux

From a source checkout:

```sh
git clone https://github.com/KevalParmar75/saptri.git
cd saptri
sh ./install.sh --from-local
```

Or directly once releases are published:

```sh
curl -fsSL https://raw.githubusercontent.com/KevalParmar75/saptri/main/install.sh | sh
```

This installs `saptri` and `obscura/` into `~/.local/bin` (override with `--install-dir <dir>` or `SAPTRI_INSTALL_DIR`), appends `~/.local/bin` to `~/.zshrc` / `~/.bashrc` / `~/.profile` if missing, verifies `SHA256SUMS` for release tarballs, and runs `saptri doctor`.

## Verify Installation

Run from any directory:

```sh
saptri doctor
```

Expected healthy checks:
- `Binary`: path to `saptri` executable and `Install on PATH: yes`.
- `Obscura`: detected binary path + version (`obscura 0.2.9`), or `NOT FOUND` warning if skipped.
- `Crawler`: `builtin direct HTTP` (outside repo) or `scrapling (.venv isolated worker)` (inside repo if `.venv` exists).
- `Config / Vault`: OS config directory and configured provider summary without printing secrets.
