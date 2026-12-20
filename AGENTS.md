# Hive agent instructions

Hive is an obsidian + amber Rust/GPUI fork of VS Code 1.151.0 (README.md) extended with built-in AI (`hive-ai`), custom shell/settings UI (`hive-ui`), and zero-cloud LAN collaboration (`hive-collab`). Upstream VS Code is a checkout in `upstream/` (`VSCODE_SRC`), never edited: upstream changes the port needs live in `port/patches/*.patch` and `port/product.json`.

The owner's message wins over this file. This file wins over a skill, a document and a comment in the code: where two of them disagree, follow the higher one and name the disagreement in the report.

## Critical safety rules

- Never edit `upstream/`. Any upstream change needed by the port goes in `port/patches`.
- Never touch another session's worktree (`git worktree list`), and never push to `main` unless the owner asked for it.
- The repository is public: no credentials, personal data, host names or internal links in code, commits, pull requests or docs. Name a secret by its env var (`OPENCODE_API_KEY`, etc.), never by its value.
- Do NOT run `cargo clean` — keep the existing `dev` profile cache with `rust-lld.exe`.
- Add `// SPDX-License-Identifier: MPL-2.0` to every newly created `.rs` file.
- Keep the obsidian + amber theme across Hive UI surfaces (`#111317` canvas, `#16191f` surface, `#232730` border, `#f59e0b` amber accent).

## Hive custom crates (read this before touching AI, Settings, or Collab)

| Crate | Purpose | Key files | Verify |
|---|---|---|---|
| `native/crates/hive-ai` | AI providers, SSE streaming, tool loop, image gen, CLI bridge (`agy`) | `config.rs` (`AiProvider`, `AiConfig`, `effective_api_key`, `effective_base_url`), `client.rs` (locked `HIVE_SYSTEM_PROMPT`, 12-round `delta.tool_calls` loop, inline diff builder), `sse.rs`, `tools.rs` (15 tools, `CREATE_NO_WINDOW`), `cli_bridge.rs` (`agy` via `%LOCALAPPDATA%\agy\bin\agy.exe`) | `cargo test --manifest-path native/Cargo.toml -p hive-ai` |
| `native/crates/hive-ui` | Hive AI panel, Settings modal, chat history, Improve Loop, LAN Collab runtime bridge | `hive_ai.rs` (state, parallel `spawn_drones`, Improve Loop), `hive_ai_view.rs`, `hive_chat_history.rs` (`~/.hive/chats/`), `hive_settings_modal.rs` (text cursor/selection/`Ctrl+A/C/X/V/Backspace`, AI Providers, Turbo Mode, LAN Collab), `hive_ai_settings_view.rs`, `hive_collab_runtime.rs` (`LanCollabRuntime`, `explorer_dirty`, pending live edits) | `cargo test --manifest-path native/Cargo.toml -p hive-ui` |
| `native/crates/hive-collab` | Zero-cloud LAN collaboration over QUIC TLS 1.3 (UDP only) + mDNS-SD | `protocol.rs` (`ControlMessage::{MemorySync, DirSync, LiveBuffer}`, `PresenceUpdate`), `lib.rs` (`CollabHost`, `CollabClient`, 30 ms stat-gated watcher, 4000 files / 2000 dirs / 2 MiB caps), `presence.rs` (`PRESENCE_MIN_INTERVAL = 30 ms`, 5s dim), `discovery.rs`, `session.rs`, `transport.rs`, `ai_proxy.rs` | `cargo test --manifest-path native/Cargo.toml -p hive-collab` |

### AI providers & config (`~/.hive/ai_config.json`)

- **5 providers in `AiProvider::ALL`:** `OpenRouter` (default, backward-compatible when `provider` is missing), `OpenAiCompatible`, `OpencodeZen` (`https://opencode.ai/zen/v1`), `OpencodeGo` (`https://opencode.ai/zen/go/v1`), and `CliBridge` (`agy`).
- **OpenCode Zen & Go:** share `opencode_api_key` (fallback order: `opencode_api_key` → `api_key` → `OPENCODE_API_KEY` env var) and `opencode_base_url` (blank = provider default URL). Always use `config.effective_api_key()` and `config.effective_base_url()` in HTTP code.
- **Built-in system prompt:** `HIVE_SYSTEM_PROMPT` in `hive-ai/src/client.rs` is locked and always prepended (read-only in Settings UI).
- **Workspace root:** Explorer's active folder (`workbench.folder`) flows into `hive_ai.workspace_root` and `OpenRouterClient::stream_chat_in_dir` / `agy` `cwd` — never let tools default to the Hive executable directory.
- **Windows subprocesses:** always pass `creation_flags(0x0800_0000)` (`CREATE_NO_WINDOW`) when spawning `agy`, `rg`, `git`, `powershell`, or `ipconfig` so consoles never flash.
- **Guardrails:** destructive tools (`delete_file`, risky `run_command`) ask for confirmation unless `turbo_mode` is ON. `generate_image` rejects path traversal outside the workspace root.

### Zero-cloud LAN Collab (UDP-only QUIC)

- **Single UDP port (QUIC TLS 1.3):** reliable stream carries handshake, `LiveBuffer` (instant unsaved typing without `Ctrl+S`), `MemorySync` (saved/created/deleted files), and `DirSync` (empty/new/deleted folders); unreliable QUIC datagrams carry `PresenceUpdate` (30 ms cursors, selections, typing indicator). mDNS discovery uses UDP multicast `5353`. No TCP port is used.
- **30 ms loop everywhere:** `workbench.rs` tick timer, `hive-collab/src/lib.rs` file/dir watchers, and `PRESENCE_MIN_INTERVAL` all run at `30 ms`.
- **In-memory live edits:** `OpenEditor::apply_remote_collab_text` applies remote buffer edits via minimal prefix/suffix diff without touching the local undo stack. Remote carets, translucent selections, and floating nickname pills render in `native/crates/app/src/workbench/editor_view.rs`.
- **Explorer refresh:** whenever remote `MemorySync` or `DirSync` arrives, `LanCollabRuntime` sets `explorer_dirty = true` and `workbench.rs` calls `folder.refresh()`.
- **VPN discovery:** `detect_all_local_ips()` surfaces `Radmin VPN` (`26.x.x.x`), `Tailscale` (`100.x.x.x`), `Hamachi` (`25.x.x.x`), and `LAN` addresses first, and `hive://` URLs are filtered out of `parsed.positional` in `app/src/main.rs`.

## Windows local build & environment quirks

- **Fastest build loop:** use `cargo build --manifest-path native/Cargo.toml -p app --bin hive` (`dev` profile with `rust-lld.exe`). Avoid `fat` LTO release builds unless explicitly asked — they take 35+ minutes with negligible runtime gain over `dev`.
- **Shell is Windows PowerShell 5.1:** do not use `&&`/`||` (use `;` and check `$LASTEXITCODE`). `rg` and `bun` may not be on `PATH` locally — use `Select-String` when `rg` is missing.
- **Git push conflicts:** GitHub Actions may push commits (`update-issue-release-options`, `update-flake`) to `main` after releases. Always run `git pull --rebase origin main; git push origin main`.
- **NSIS installer (`C:\Program Files (x86)\NSIS\makensis.exe`, `port/tools/windows/hive.nsi`):** must bundle a complete self-contained `resources/app/` layout to prevent `os error 3`, missing icons, and HTTP 404 webviews:
  - `hive.exe` and `bin\hive.cmd`
  - `resources\app\product.json` (merged from `port/product.json` with 3-part semver `version`, integer `release`, `quality: "stable"`, full `commit` SHA, RFC3339 `date`, `target: "user"`)
  - `resources\app\package.json` (from `upstream/package.json`)
  - `resources\app\node_modules\@vscode\codicons` (all UI icons)
  - `resources\app\extensions\` (`upstream/extensions` + `port/extensions`)
  - All 4 runtime asset paths from `port/tools/package/app-files.ts`: `src/vs/platform/accessibilitySignal/browser/media`, `src/vs/workbench/contrib/terminal/common/scripts`, `src/vs/workbench/contrib/webview/browser/pre`, `src/vs/workbench/browser/media/code-icon.svg`.
- **Auto-updater feed JSONs (`win32-x64-user.json` and `win32-x64.json`):** MUST be written **without UTF-8 BOM** (`[System.Text.UTF8Encoding]::new($false)`, verify first byte is `123` = `'{'`). Required fields: `version` (commit SHA), `timestamp` (Unix ms integer), `productVersion` (3-part semver), `release` (integer), `sha256hash` (lowercase), `url` (direct GitHub Release download URL).
- **Do not cut a GitHub release unless the owner explicitly asks for one.**

## Port state & core docs

The port's state, about 1 MB: search it with `rg`/`Select-String`, never read it whole.

- `port/ledger.md`: open work, decisions, milestones with "done when" checks; `port/ledger/done.md`: closed work. `port/ledger/units/<area>.md`: one row per upstream unit. Check agreement with `bun port/tools/ledger/ledger-check.ts` when `bun` is available.
- `port/notes.md`: decisions, traps and findings per milestone.
- `ARCHITECTURE.md`: crates, processes, key/frame paths, invariants. Read before cross-module changes.
- `docs/README.md`: map from code paths to area docs and shared helpers.
- `docs/recipes.md`: steps to start a task, close a gap, add a command, cover every surface and ship.
- `GLOSSARY.md`: port terms (unit, gap, verified, lane, gate).
- `docs/memory-safety.md`: read before changing `unsafe`, FFI, raw pointers, or `Send`/`Sync`.
- `docs/performance.md`: read before changing `render`, `key_context`, list rows, tokenization, or startup.

## Rules

- Port 1:1 with upstream 1.151.0 for core VS Code features; cite upstream files. Intentional Hive divergences belong in `port/notes.md` or Hive's own crates (`hive-ai`, `hive-ui`, `hive-collab`).
- Use `port/tools/infra/studio '<cmd>'` for remote builds/tests when SSH Studio access exists; otherwise build locally. Run GUI tools on Studio with `--lane`.
- Run tests with `port/tools/checks/cargo-test [-p <crate>] <filter>` when available, or `cargo test --manifest-path native/Cargo.toml -p <crate>` on Windows.
- Markdown: one paragraph per source line, no hard wrapping.
- Whenever you update `README.md`, keep `site/` in sync (coverage, benchmarks, versions, platforms, download links).
- UI labels use title-style capitalization, as upstream's.
- Remove temporary files and scripts made while working.
- Release channel by tag: ending in `-insider` = GitHub pre-release; otherwise = GitHub latest (stable).
- Release notes follow [the template](.github/RELEASE_TEMPLATE.md) and [the release checklist](docs/packaging.md#release-notes).
- `unsafe` only in `app` and `exthost`, each block under a `// SAFETY:` comment and listed in `docs/memory-safety.md`.
- Speed and memory are the product (`docs/performance.md`): avoid I/O and whole-document/whole-tree work on the main thread in hot paths.
- Before writing a substantial new subsystem from scratch, check how 2 or 3 open-source projects do it and note the choice in `port/notes.md`.
- Cite code as a path plus symbol, never a line number, in permanent docs. After renaming/moving/deleting symbols: `bun port/tools/ci/docs-check.ts`.

## Orchestration

The lead in the owner's thread is always the [director](.agents/profiles/director.md). Handle simple local tasks and direct commands yourself unless the owner requests agents/team. For parallel non-overlapping slices, issue batches, audits, independent reviews, or security-sensitive changes, delegate cleanly with non-overlapping file ownership (`invoke_subagent` or [`$hive-team`](.agents/skills/hive-team/SKILL.md)).

Only the director assigns work, requests corrections and accepts results. Each worker follows its brief and profile, reports directly to the director and never delegates. “Bez agentów” keeps all work in the current thread.

## Agent skills & triage

### Issue tracker & pull requests

- GitHub Issues in `v3nn7/hive` via `gh` (`docs/agents/issue-tracker.md`).
- Open pull requests through `.agents/skills/pr/SKILL.md`.

### Triage labels

Role labels: `needs-triage`, `needs more info`, `ready-for-agent`, `ready-for-human`, `wontfix`. Platform labels: `platform:linux`, `platform:macos`, `platform:windows`. Layer labels: `layer:native`, `layer:port`, `layer:infra`. Signal labels: `risk:high`, `needs-repro`.

#### Area-to-codebase map

| Label | Meaning | Code | Verify |
|---|---|---|---|
| `area:editor` | Code editor, diff and merge editors, minimap, decorations | `native/crates/app/src/editor.rs`, `native/crates/app/src/editor`, `native/crates/app/src/workbench/editor_view.rs`, `native/crates/diff`, `docs/editor.md` | `cargo test -p app editor::` and `cargo test -p diff` |
| `area:workbench` | Tabs, editor groups, side bar, activity bar, menus, title bar, themes | `native/crates/app/src/workbench/layout.rs`, `native/crates/app/src/workbench/part_view.rs`, `native/crates/app/src/workbench/editor_groups.rs`, `native/crates/app/src/editor_grid.rs`, `native/crates/app/src/menus.rs`, `native/crates/app/src/theme.rs`, `docs/workbench.md` | `cargo test -p app workbench::layout` |
| `area:extensions` | Extensions view, marketplace, extension host, extension API | `native/crates/exthost`, `native/crates/app/src/extensions_model.rs`, `native/crates/app/src/host_sync.rs`, `port/patches`, `port/tools/extensions`, `docs/extension-host.md`, `docs/extensions.md` | `cargo test -p exthost` |
| `area:webviews` | Webviews and webview panels or views | `native/crates/app/src/webview.rs`, `native/crates/app/src/webview`, `docs/webviews.md` | `cargo test -p app webview::` |
| `area:window-platform` | Native window and OS integration | `native/crates/app/src/win32.rs`, `native/crates/app/src/x11.rs`, `native/crates/app/src/dialog.rs`, `native/crates/app/src/launch.rs`, `native/crates/app/src/windows_state.rs`, `docs/platform.md` | `cargo test -p app dialog::` |
| `area:performance` | CPU or memory that is not one feature | `native/crates/app/src/perf.rs`, `native/crates/app/src/workbench/scroll_frame_time.rs`, `port/tools/perf`, `port/budgets.json`, `docs/performance.md` | `cargo test -p app scroll_frame_time` |
| `area:workspace-files` | Files, folders, watching, session restore, CLI | `native/crates/files`, `native/crates/app/src/explorer.rs`, `native/crates/app/src/backups.rs`, `native/crates/app/src/file_dialog.rs`, `docs/files-and-search.md` | `cargo test -p files` and `cargo test -p app explorer::` |
| `area:terminal` | Integrated terminal, PTY, terminal input | `native/crates/app/src/terminal.rs`, `native/crates/app/src/terminal`, `native/crates/ghostty_vt`, `native/crates/app/src/workbench/terminal_view.rs`, `docs/terminal.md` | `cargo test -p app terminal::` and `cargo test -p ghostty_vt` |
| `area:localization` | Display language, translations, language packs | `native/crates/app/src/nls.rs`, `native/crates/app/src/nls`, `native/crates/exthost/src/language_packs.rs`, `port/tools/translation` | `cargo test -p app nls::` and `cargo test -p exthost language_packs` |
| `area:install-updates` | Packaging, installers, distribution, updates | `native/crates/app/src/update.rs`, `native/crates/app/src/update`, `port/tools/release`, `port/tools/package`, `port/tools/windows/hive.nsi`, `port/product.json`, `docs/packaging.md` | `cargo test -p app update::` |
| `area:git-scm` | Source Control, Git, staging, blame, SCM graph | `native/crates/app/src/scm.rs`, `native/crates/app/src/scm_history.rs`, `native/crates/app/src/workbench/scm_view.rs`, `docs/scm.md` | `cargo test -p app scm::` |
| `area:settings-keybindings` | Settings, keybindings, keyboard layouts | `native/crates/config`, `native/crates/storage`, `native/crates/app/src/keybindings.rs`, `native/crates/app/src/settings_editor.rs`, `native/crates/hive-ui/src/hive_settings_modal.rs`, `docs/settings-and-storage.md` | `cargo test -p config`, `cargo test -p storage`, `cargo test -p app keybindings::` |
| `area:debug-tasks` | Debugging, tasks, testing, Problems | `native/crates/app/src/debug.rs`, `native/crates/app/src/debug`, `native/crates/app/src/tasks.rs`, `native/crates/app/src/testing.rs`, `docs/debug.md`, `docs/test-explorer.md` | `cargo test -p app debug::` and `cargo test -p app tasks::` |
| `area:rendering` | GPUI drawing and drawing primitives | `native/vendor/gpui-fast`, `native/crates/pixeldiff`, `native/crates/app/src/workbench/part_view.rs`, `port/tools/ui/pixel-check` | `cargo test -p pixeldiff` |
| `area:ai` | Hive AI panel, providers, tools, Improve Loop, Swarm, chat history | `native/crates/hive-ai`, `native/crates/hive-ui/src/hive_ai*.rs`, `native/crates/hive-ui/src/hive_chat_history.rs`, `native/crates/hive-ui/src/hive_loop.rs`, `native/crates/hive-ui/src/hive_drone_diff.rs`, `native/crates/app/src/workbench/inline_completions.rs`, `native/crates/app/src/ghost_text.rs` | `cargo test -p hive-ai` and `cargo test -p hive-ui` |
| `area:collab` | Zero-cloud LAN collaboration (QUIC/UDP, mDNS, remote cursors, live sync) | `native/crates/hive-collab`, `native/crates/hive-ui/src/hive_collab*.rs`, `native/crates/app/src/workbench/editor_view.rs` | `cargo test -p hive-collab` |
| `area:notebooks` | Notebooks and Jupyter | `native/crates/app/src/notebook.rs`, `native/crates/app/src/notebook`, `docs/notebooks.md` | `cargo test -p app notebook::` |
| `area:languages` | Grammars and language features | `native/crates/textmate`, `native/crates/treesitter`, `native/crates/app/src/languages.rs`, `native/crates/app/src/syntax.rs`, `docs/tree-sitter.md` | `cargo test -p textmate`, `cargo test -p treesitter` and `cargo test -p app syntax::` |
| `area:remote` | Remote-SSH, WSL, remote servers | No folder of its own. Remote, SSH, WSL and tunnels are removed | `cargo test -p app the_status_bar_has_no_remote_indicator` |
| `area:search` | Search and replace across files | `native/crates/search`, `native/crates/app/src/search_model.rs`, `native/crates/app/src/workbench/search_view.rs`, `docs/files-and-search.md` | `cargo test -p search` and `cargo test -p app search_model::` |

### Domain docs

Single-context: `GLOSSARY.md` at the root, extended by `/domain-modeling` when a term is resolved; decisions in `port/notes.md`. See `docs/agents/domain.md`.
