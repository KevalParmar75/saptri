# Third-Party Notices

Saptri builds upon open-source Rust crates, bundled SQLite, and optional external tools/workers.

## Direct Rust Dependencies (`Cargo.toml` / `Cargo.lock`)

Versions and license identifiers below were inspected directly from `Cargo.lock` and crate manifests in this workspace:

| Crate | Version(s) | License (SPDX) |
| --- | --- | --- |
| `aes-gcm` | 0.10.3 | `Apache-2.0 OR MIT` |
| `anyhow` | 1.0.105 | `MIT OR Apache-2.0` |
| `async-trait` | 0.1.92 | `MIT OR Apache-2.0` |
| `axum` | 0.7.9 | `MIT` |
| `base64` | 0.22.1, 0.23.1 | `MIT OR Apache-2.0` |
| `chrono` | 0.4.46 | `MIT OR Apache-2.0` |
| `clap` | 4.6.10 | `MIT OR Apache-2.0` |
| `clipboard-win` (Windows) | 5.5.0 | `BSL-1.0` |
| `crossterm` | 0.28.1 | `MIT` |
| `directories` | 5.0.1 | `MIT OR Apache-2.0` |
| `futures` | 0.3.34 | `MIT OR Apache-2.0` |
| `rand` | 0.8.8 | `MIT OR Apache-2.0` |
| `ratatui` | 0.29.0 | `MIT` |
| `reqwest` | 0.12.28 | `MIT OR Apache-2.0` |
| `rusqlite` (`bundled`) | 0.32.1 | `MIT` (bundles SQLite — Public Domain) |
| `rustyline` | 15.0.0 | `MIT` |
| `secrecy` | 0.10.3 | `Apache-2.0 OR MIT` |
| `serde` | 1.0.230 | `MIT OR Apache-2.0` |
| `serde_json` | 1.0.157 | `MIT OR Apache-2.0` |
| `sha2` | 0.10.9 | `MIT OR Apache-2.0` |
| `tempfile` (dev) | 3.27.0 | `MIT OR Apache-2.0` |
| `thiserror` | 1.0.69, 2.0.21 | `MIT OR Apache-2.0` |
| `tokio` | 1.54.2 | `MIT` |
| `tokio-util` | 0.7.20 | `MIT` |
| `toml` | 0.8.23 | `MIT OR Apache-2.0` |
| `tower-http` | 0.6.11 | `MIT` |
| `tracing` | 0.1.44 | `MIT` |
| `tracing-subscriber` | 0.3.23 | `MIT` |
| `tui-textarea` | 0.7.0 | `MIT` |
| `unicode-width` | 0.1.14, 0.2.0, 0.2.3 | `MIT OR Apache-2.0` |
| `url` | 2.5.9 | `MIT OR Apache-2.0` |
| `uuid` | 1.29.3 | `Apache-2.0 OR MIT` |
| `zeroize` | 1.9.2 | `Apache-2.0 OR MIT` |

Transitive dependencies are resolved in `Cargo.lock`; maintainers should run `cargo deny` or `cargo about` before distributing release binaries to generate full transitive license notices.

## Bundled / Optional External Components

- **Obscura (`h4ckf0r0day/obscura`)**: Optional/bundled headless browser binary (`v0.2.9` referenced in `scripts/install-obscura.ps1`) distributed in release archives alongside `saptri` for JS SPA rendering and anti-bot fallback. Maintainers bundling Obscura in release archives must verify and include Obscura's upstream license text and notices in release bundles.
- **Scrapling (`scrapling[fetchers]>=0.3.0`)**: Optional development-only Python worker (`workers/scrapling/requirements.txt`), not required or bundled in end-user native releases.
- **Visual C++ Redistributable Runtime DLLs (Windows)**: When redistributing `obscura.exe` / `obscura-worker.exe` on Windows, ensure Microsoft redistribution terms for `msvcp140.dll` / `vcruntime140*.dll` are satisfied.

## Project License

Saptri is licensed under the **Apache License, Version 2.0** (see [LICENSE](LICENSE)).
