# Quickstart

Get from source or binary install to your first verified research answer in five steps.

## 1. Install or Build `saptri`

On Windows from the repo checkout:

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1 -FromLocal
```

Refresh your terminal `PATH` (or open a new terminal) and check health:

```powershell
saptri doctor
```

## 2. Connect a BYOK Model Provider

Launch the interactive provider wizard:

```sh
saptri connect
```

Or launch `saptri` and run `/connect` in the TUI/REPL:

1. Select a provider (for example: `OpenAI`, `Anthropic`, `Google Gemini`, `NVIDIA NIM`, `Groq`, `OpenRouter`, `Ollama`, or `Custom Endpoint`).
2. Confirm or customize the **profile ID** (e.g., `gemini`, `nvidia_nim`, `ollama`), **API protocol**, and **base URL**.
3. Enter your API key (masked input; encrypted with AES-256-GCM at rest in your local vault). Local Ollama/LM Studio profiles can omit keys.
4. Test credentials and optionally discover models, then select a default model.

> [!TIP]
> Alternatively, set the provider's environment variable (for example `GEMINI_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GROQ_API_KEY`, or `NVIDIA_API_KEY`) and select the provider in `/connect` with an empty vault entry.

## 3. Launch the Interactive Terminal UI

From any project or empty workspace directory:

```sh
saptri
```

Useful launch flags:
- `saptri -w path\to\project` — Open a specific workspace folder.
- `saptri --plain` — Use the sequential text REPL instead of the full-screen TUI.
- `saptri -r <session_id_prefix>` — Resume a previous session.

## 4. Run a Quick Prompt or Autonomous Research

In the welcome composer:
- Press **`F6`** (or **`Shift+Tab`**) to toggle between **`Research`** (interactive tool-enabled Q&A) and **`Deep Research`** (auto-generates a 3–6 step structured plan first).
- Type a prompt and press **`Enter`**, or run `/research <topic>`.

Example prompt:
```text
/research Compare SQLite and DuckDB for embedded analytical workloads using primary documentation.
```

## 5. Approve Tools and Inspect Output

- If `fetch_webpage` or `write_research_note` is requested (both default to `ask` policy), press **`y`** (once), **`a`** (allow for session on non-sensitive tools like `fetch_webpage`), or **`n`** (deny).
- Press **`F2`** to inspect live tool runs (`web_search`, `fetch_webpage`, `record_source`, `record_finding`).
- Run **`/sources`**, **`/verify`**, or **`/report my_report.md`** to inspect citations and save a Markdown report in `reports/`.
