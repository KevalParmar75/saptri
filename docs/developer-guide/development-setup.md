# Development Setup

## Repository Layout

```text
.
├── Cargo.toml                 # 9-crate workspace (saptri-*)
├── install.ps1 / install.sh   # Local-build & release installers
├── scripts/
│   ├── cargo.ps1              # Windows local toolchain wrapper (.toolchain\rustup, cargo, mingw64)
│   ├── install-obscura.ps1    # Downloads & verifies Obscura into .toolchain\obscura
│   └── package-release.ps1    # Builds dist\saptri-<target>.zip + SHA256SUMS
├── crates/
│   ├── core/ vault/ providers/ storage/ tools/ mcp/ runtime/ server/ cli/
└── workers/scrapling/         # Optional dev-only Python Scrapling worker
```

## Windows Setup (Repo-Local Toolchain)

Clone [KevalParmar75/saptri](https://github.com/KevalParmar75/saptri):

```powershell
git clone https://github.com/KevalParmar75/saptri.git
cd saptri
```

This repository includes `scripts/cargo.ps1` so Rust builds run via `.toolchain\rustup`, `.toolchain\cargo`, and `.toolchain\mingw64` when present:

```powershell
# Run workspace tests (offline once crates are cached)
powershell -ExecutionPolicy Bypass -File .\scripts\cargo.ps1 test --workspace --offline

# Build debug or release binary
powershell -ExecutionPolicy Bypass -File .\scripts\cargo.ps1 build --bin saptri --offline
powershell -ExecutionPolicy Bypass -File .\scripts\cargo.ps1 build --release --bin saptri --offline

# Optional: fetch Obscura into .toolchain\obscura
powershell -ExecutionPolicy Bypass -File .\scripts\install-obscura.ps1

# Optional: install release binary + Obscura into %LOCALAPPDATA%\Saptri\bin
powershell -ExecutionPolicy Bypass -File .\install.ps1 -FromLocal -SkipBuild
```

## Unix Setup (macOS / Linux)

```sh
cargo test --workspace
cargo build --release --bin saptri
sh ./install.sh --from-local --skip-build
```

## Optional Scrapling `.venv` Worker (Dev Only)

If you want to develop or test `workers/scrapling/worker.py`:

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r workers\scrapling\requirements.txt
```

`WorkerConfig::discover` automatically selects `.venv` + `workers/scrapling/worker.py` when run inside a checkout containing both. End-user builds omit Python completely and use `DirectHttpCrawler` + `obscura`.
