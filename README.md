# Hive

**Hive** is a fast, native AI coding IDE built in Rust on GPUI — designed for single-agent planning, parallel swarm drones, local `.hive/memory` graphs, and zero-cloud LAN collaboration.

![Hive Icon](port/assets/icon.png)

## Highlights

- **Obsidian + Amber Workspace:** Matte obsidian surfaces (`#0d0e11` / `#111317` / `#16191f`), crisp `1px` borders (`#232730`), and warm amber accents (`#f59e0b` / `#fbbf24`) across the entire shell, menus, tabs, sidebars, bottom dock, welcome screen, and centered Settings Modal.
- **Persistent Hive AI Panel:** 3-way tab switcher (`Single` | `Swarm (active/60)` | `Memory Graph`) with real-time non-blocking token streaming (~30 fps), Markdown rendering with code-block Copy buttons, `+ Active File` and `+ Memory Context` pills, and a dense 60-slot drone grid.
- **AI Providers (`~/.hive/ai_config.json`):**
  - **OpenRouter** (default) — supports separate **`Single / Orchestrator Model ID`**, **`Swarm / Drone Model ID`** (e.g., `mistralai/mistral-5-nano`), and **`Image Model ID`**.
  - **OpenAI-Compatible** — custom Base URL and optional Bearer token.
  - **Antigravity CLI (`agy`) `cli_bridge`** — auto-detects `agy` (including `%LOCALAPPDATA%\agy\bin\agy.exe` on Windows), checks auth status (`agy login --status`), streams `stdout`/`stderr` live, and provides a one-click `Sign In (agy login)` launcher.
- **Built-in Agent Tools (15):** Scoped safely to the active workspace root, with **`spawn_drones`** gated exclusively to the `Single` orchestrator:
  - Core: `read_file`, `write_file`, `replace_in_file`, `list_dir`, `search_code` (`rg`), `delete_file`
  - Terminal & Diagnostics: `run_command`, `get_diagnostics`
  - Hive: `memory_read`, `memory_write`, `get_git_diff`, `spawn_drones`
  - Autonomous & Vision: `open_file_in_editor`, `fetch_url`, `generate_image` (OpenRouter image generation)
- **Turbo Mode & Guardrails:** Destructive actions (`delete_file`, risky shell commands) require confirmation by default and execute unattended when `turbo_mode` is enabled.
- **Improve Loop (`Loop ∞`):** Unattended AFK iteration toggle right next to `Send` / `Dispatch Swarm`, with presets (`3`, `5`, `10`, `∞`), `Stabilize` vs `Expand & Polish` modes, `Manual Stop` vs `Stop on clean build + tests`, live `Loop #k · <phase>` status, and a completion summary card.
- **Native Memory Graph:** GPUI `canvas` force-directed visualizer for `.hive/memory/*.md` notes with pan/zoom, hover highlights, and cooling to 0% CPU once settled (zero WebView).
- **Zero-Cloud LAN Collaboration (`hive-collab`):** mDNS discovery (`_hive-collab._udp.local.`), QUIC TLS 1.3 (`quinn` + `rcgen`), 6-digit PIN pairing, granular per-peer permissions, ~25 Hz presence updates, Diff Conflict Guard, and strict host-only OpenRouter API key isolation (`or-...abcd · verified` fingerprint).

## Architecture

| Crate | Purpose |
|---|---|
| `native/crates/hive-ai` | Headless OpenRouter & `agy` `cli_bridge` client, SSE streaming, 15 workspace tools, `generate_image`, Turbo Mode policy (zero GPUI dependency) |
| `native/crates/hive-collab` | Headless LAN collaboration runtime: mDNS-SD, QUIC TLS 1.3, pairing PIN, presence throttling, host-only AI proxy (zero GPUI dependency) |
| `native/crates/hive-ui` | Hive obsidian + amber UI panels: `HiveAiView`, `HiveSettingsModal`, `MemoryGraph`, `InlineDroneDiff`, `HiveLoop`, `HiveCollabView`, Markdown renderer |
| `native/crates/app` | Main IDE workbench shell, editor, terminal, explorer, SCM, search, extensions, and global theme |

## Quick Start (Windows)

### Prerequisites

- Rust toolchain (`stable-x86_64-pc-windows-msvc` — includes `rust-lld.exe`, configured in `native/.cargo/config.toml`)
- `cmake` and `zig` on `PATH`
- Shallow checkout of VS Code in `upstream/` (never committed, read-only):

```powershell
git clone --depth 1 https://github.com/microsoft/vscode.git upstream
```

### Build & Run

```powershell
cargo build --manifest-path native/Cargo.toml -p app --bin hive
.\native\target\debug\hive.exe
```

For faster local release testing (thin LTO):

```powershell
cargo build --profile release-fast --manifest-path native/Cargo.toml -p app --bin hive
```

### Run Crate Tests

```powershell
cargo test -p hive-ai --manifest-path native/Cargo.toml
cargo test -p hive-collab --manifest-path native/Cargo.toml
```

### Windows NSIS Installer

Build the per-user installer (includes optional **Install Antigravity CLI (`agy`)** component):

```powershell
.\port\tools\windows\build-nsis.ps1 -Arch x64
```

## Configuration

Open **Hive Settings** with **`Ctrl+,`**, the bottom-left Activity Bar gear icon, or the gear icon in the right Hive AI panel. Settings are persisted to `~/.hive/ai_config.json` (excluded from Git via `.gitignore`).

## License & Notices

Project-owned code and new files are licensed under the **Mozilla Public License Version 2.0 (`MPL-2.0`)** — see [LICENSE.txt](LICENSE.txt).

Upstream and third-party attributions (including RSCode under Apache-2.0, Visual Studio Code under MIT, and `poo` under MIT) are preserved in [NOTICE.txt](NOTICE.txt) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
