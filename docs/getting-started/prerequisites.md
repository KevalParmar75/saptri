# Prerequisites

Saptri separates **end-user runtime requirements** (no Python or Rust compiler needed when installing a binary bundle) from **source build / contributor requirements**.

## End-User Runtime (Binary Install)

- **Operating System**:
  - **Windows**: 64-bit Windows (`x86_64`) via PowerShell / Windows Terminal.
  - **Linux / macOS**: `x86_64` or `arm64`/`aarch64` *(install script provided; prebuilt GitHub releases pending first tagged release)*.
- **Python**: **Not required** for end-user installs. Web search and fetching run natively in Rust (`DirectHttpCrawler`, `MojeekSearchBackend`, `WikipediaSearchBackend`, `HnAlgoliaSearchBackend`, `SearxngSearchBackend`) plus the bundled `obscura` headless browser binary.
- **Model Credentials (BYOK)**:
  - At least one cloud LLM API key (e.g., OpenAI, Anthropic, Google Gemini, NVIDIA NIM, Groq, OpenRouter, DeepSeek, Mistral, xAI), **OR**
  - A local OpenAI-compatible / Ollama server (`ollama`, `lmstudio`, `vllm`, or `custom`).
- **Network Access**: Required for remote LLM APIs, web search, and webpage fetching (offline local LLMs + workspace file tools work without internet).

## Building from Source (Developers)

- **Rust Toolchain**: Stable Rust (`edition = "2021"`). On Windows in this repo checkout, `scripts/cargo.ps1` uses a repo-local toolchain under `.toolchain/` (`rustup`, `cargo`, and `mingw64` if present) without polluting global toolchain state.
- **C Compiler / Linker**: Standard platform linker (`mingw64` / MSVC on Windows; `cc` on Unix) for building `rusqlite` (`bundled` SQLite).
- **Optional — Obscura Browser**: Needed if you want headless browser SPA rendering and HTTP 403/429/503 anti-bot escalation during source builds (install into `.toolchain\obscura` on Windows via `scripts/install-obscura.ps1`).
- **Optional — Python 3.12+ `.venv` + Report / Scrapling Workers**: Needed only if you want formatted **PDF/DOCX/chart** reports (`workers/report/worker.py`, `workers/report/requirements.txt`) or the optional isolated Scrapling crawler (`workers/scrapling/worker.py`, `workers/scrapling/requirements.txt`). PDF rendering uses Playwright Chromium with automatic fallback to system Microsoft Edge or Google Chrome.
- **Optional — Self-Hosted SearXNG**: Only needed if you configure `SEARXNG_URL` or `searxng_url` in `saptri.toml`.
