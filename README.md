<h1 align="center">
  <img src="port/assets/readme-banner.png" alt="Hive — Visual Studio Code, rebuilt in Rust" width="100%">
</h1>

<p align="center">
  <a href="#download"><b>Download</b></a>
  &nbsp;·&nbsp;
  <a href="#benchmark">Benchmark</a>
  &nbsp;·&nbsp;
  <a href="#coverage">Coverage</a>
  &nbsp;·&nbsp;
  <a href="#translation">Translation</a>
  &nbsp;·&nbsp;
  <a href="#build">Build</a>
</p>

<p align="center">
  Use your VS Code settings, shortcuts and extensions on macOS, Linux and Windows.
</p>

## Benchmark

[Compare Hive with VS Code and Zed in the latest release notes](https://github.com/v3nn7/hive/releases/latest).

![Hive editing its own Rust source in the Dark Modern theme](port/assets/readme-editor.png)

## Coverage

<!-- coverage:start -->
![652 of 678 items done. 416 of the 442 parts of VS Code 1.151.0 the port covers match upstream 1:1.](port/assets/coverage.svg)

The [ledger](port/ledger.md) tracks 442 parts and 236 milestone tasks. A part matches VS Code 1:1 when upstream tests or a named check against VS Code pass. The count excludes 156 parts left out by design.

<details><summary>26 parts with open gaps · Area and milestone details</summary>

Each part counts once, even when several issues describe its gaps.

- `workbench/contrib/webview` · 9 gaps
- `editor/browser` · 5 gaps
- `platform/globalKeybindings` · 2 gaps
- `workbench/contrib/codeEditor` · 2 gaps
- `workbench/contrib/scm` · 2 gaps
- `workbench/parts/editor` · 2 gaps
- `workbench/parts/titlebar` · 2 gaps
- `workbench/services/views` · 2 gaps
- `extension/typescript-language-features` · 1 gap
- `mainthread/MainThreadTextEditors` · 1 gap
- `mainthread/MainThreadTreeViews` · 1 gap
- `platform/dialogs` · 1 gap
- `platform/environment` · 1 gap
- `platform/files` · 1 gap
- `platform/launch` · 1 gap
- `platform/window` · 1 gap
- `platform/workspaces` · 1 gap
- `seam/bun-runtime` · 1 gap
- `workbench/contrib/markers` · 1 gap
- `workbench/contrib/terminal` · 1 gap
- `workbench/contrib/testing` · 1 gap
- `workbench/parts/views` · 1 gap
- `workbench/services/contextmenu` · 1 gap
- `workbench/services/history` · 1 gap
- `workbench/services/storage` · 1 gap
- `workbench/services/textfile` · 1 gap

**Parts by area**

- Built-in extensions: languages, themes, Git, Markdown, npm · 89 verified, 1 with gaps, 6 left out
- Workbench features: debug, Git, terminal, search, settings, extensions view · 67 verified, 6 with gaps, 34 left out
- Platform services: files, configuration, keybindings, windows, updates · 62 verified, 7 with gaps, 43 left out
- Workbench services: editors, views, layout, themes, storage · 62 verified, 5 with gaps, 30 left out
- Extension API: the calls extensions make into the editor · 57 verified, 2 with gaps, 31 left out
- Editor features: find, folding, suggest, hover, multi-cursor · 57 verified, 0 with gaps, 3 left out
- Window parts: title bar, activity bar, side bar, panel, status bar · 9 verified, 3 with gaps, 2 left out
- Extension host: runs unmodified VS Code extensions · 6 verified, 1 with gaps, 0 left out
- Whole-app checks: look, memory, no telemetry, Open VSX gallery · 5 verified, 0 with gaps, 0 left out
- Text editor core: model, view, cursor · 1 verified, 1 with gaps, 2 left out
- Port-only features: settings import from VS Code · 1 verified, 0 with gaps, 0 left out
- Base library · 0 verified, 0 with gaps, 5 left out

**Milestone tasks**

- M23 Linux · 35 of 35 done
- M24 Windows · 36 of 36 done
- M21 uplift · 54 of 54 done
- M29 uplift · 72 of 72 done
- M33 uplift · 39 of 39 done

</details>
<!-- coverage:end -->

Left out on purpose: AI features, Microsoft services, telemetry, remote and tunnels, by decision ([port/notes.md](port/notes.md)), and upstream's test infrastructure and the Electron process, IPC and DOM layers the native app replaces.

## Translation

<!-- translation:start -->
![Hive checks the language pack at 7233 of 7739 detected UI sites.](port/assets/translation.svg)

A command in the palette and the same command in a menu count separately. Of 5623 distinct English messages, 5439 have at least one lookup. A pack entry can keep the English wording.

<details><summary>Language packs and counting method</summary>

The [offline inventory](port/tools/translation/readme-translation.ts) compares the core UI with VS Code 1.151.0. It skips extension text and parts marked removed or inapplicable. It flags 506 possible missing lookups and excludes 2158 unmatched strings pending review. Run `bun port/tools/translation/readme-translation.ts --inventory` to see each use.

- 中文(繁體) (`zh-tw`, v1.148.0) · 7141 of 7233 sites
- 中文(简体) (`zh-cn`, v1.148.0) · 7141 of 7233 sites
- 日本語 (`ja`, v1.148.0) · 7141 of 7233 sites
- 한국어 (`ko`, v1.148.0) · 7141 of 7233 sites
- Deutsch (`de`, v1.148.0) · 7141 of 7233 sites
- français (`fr`, v1.148.0) · 7141 of 7233 sites
- español (`es`, v1.148.0) · 7141 of 7233 sites
- русский (`ru`, v1.148.0) · 7141 of 7233 sites
- italiano (`it`, v1.148.0) · 7141 of 7233 sites
- português (Brasil) (`pt-br`, v1.148.0) · 7141 of 7233 sites
- Türkçe (`tr`, v1.148.0) · 7141 of 7233 sites
- čeština (`cs`, v1.148.0) · 7141 of 7233 sites
- polski (`pl`, v1.148.0) · 7141 of 7233 sites
- Bahasa Indonesia (`id`, v1.0.0) · 7233 of 7233 sites
- norsk bokmål (`nb`, v1.0.0) · 7233 of 7233 sites
- Tiếng Việt (`vi`, v1.0.0) · 7233 of 7233 sites

</details>
<!-- translation:end -->

## Cost

Available logs for Claude Code, Codex and Antigravity cover 149,399 model calls across 2,027 sessions from November 23 to December 16, 2026. The [estimated cost by tool and model](port/results/project/cost.md) totals **$10,726** at OpenRouter list prices.

![Reading 18.1 billion cached tokens cost $3,653. At the full input price the same tokens would cost $74,018.](port/assets/cost.svg)

## Download

**[Download the latest release](https://github.com/v3nn7/hive/releases/latest)** · [All releases and Insiders](https://github.com/v3nn7/hive/releases)

> [!WARNING]
> Only download Hive from [GitHub Releases](https://github.com/v3nn7/hive/releases).

| System | Installation |
| --- | --- |
| macOS | Verifies the app signature and moves Hive into Applications. |
| Windows | Run User Setup or extract the portable ZIP from GitHub Releases. |
| Linux | Choose AppImage, DEB, RPM, Flatpak, Snap or Nix. |

<details>
<summary><b>Linux</b> · Run with Nix</summary>

```sh
nix run github:v3nn7/hive
```

</details>

<details>
<summary><b>Linux</b> · Manual installation and other packages</summary>

Download the package for your architecture. In the download directory, run the matching command with your filename in place of the x64 example. Both installers resolve dependencies and add `hive` to your PATH.

**Debian 13 / Ubuntu 24.04 or newer**

```sh
sudo apt install ./Hive-1.151.0.1-linux-x64.deb
```

**Fedora**

```sh
sudo dnf install ./Hive-1.151.0.1-linux-x64.rpm
```

For AppImage and `.tar.gz`, install WebKitGTK 4.1, GTK 3 and OpenSSL 3 first.

```sh
# Debian / Ubuntu
sudo apt install libwebkit2gtk-4.1-0 libgtk-3-0t64 libssl3t64
```

```sh
# Fedora
sudo dnf install webkit2gtk4.1 gtk3 'libssl.so.3()(64bit)'
```

Linux webviews require X11. The preview has no built-in updater. See [Flatpak and Snap installation](docs/packaging.md#flatpak-and-snap-previews) or use `packages.<system>.default` from the [flake](flake.nix) with NixOS or Home Manager.

</details>

<details>
<summary><b>Windows and macOS</b> · Updates and signature checks</summary>

The macOS app and Windows User Setup update automatically. User Setup also adds `hive` to your PATH. The portable Windows ZIP links to the latest download.

The Windows release workflow signs the installer and `hive.exe` in both packages. Earlier builds are unsigned. SmartScreen may warn about a new release. [Verify a Windows download](SECURITY.md#verify-a-windows-download).

</details>

## Build

Hive implements the VS Code 1.151.0 workbench, editor and services in Rust with [GPUI](https://www.gpui.rs). Extensions run unchanged in VS Code’s extension host on Bun. The default gallery is Open VSX, and you can add other galleries as stores.

This repository contains the port. The build reads the original VS Code source from a separate checkout.

Rust (stable) with [cargo-gc](https://cargo-gc.leostera.dev) 0.2.0, [Bun](https://bun.sh) 1.4.5, Node.js 24 and [Zig](https://ziglang.org) 0.17 (it builds the terminal's libghostty-vt):

```sh
git clone --branch 1.151.0 --depth 1 https://github.com/microsoft/vscode upstream
(cd upstream && npx -y pnpm@12.26.0 install && npx -y pnpm@12.26.0 run compile)
cargo install cargo-gc --version 0.2.0 --locked
bun port/tools/build/build-exthost
(cd native && cargo gc build --release -p app)
native/target/release/hive
```

[CI](.github/workflows/ci.yml) runs the ledger, README coverage and license checks, and `cargo test --workspace` on macOS arm64 and Linux x64 and arm64, on every push to main and pull request. Windows runs by hand in [windows.yml](.github/workflows/windows.yml) while it is paused.

`port/tools/macos/package-app` (macOS) and `port/tools/linux/package-linux` make the release app. How the work is tracked and checked: [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md). Community rules: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## License

[MPL-2.0](LICENSE.txt): Hive by v3nn7, derived from RSCode by Artur Rok (Apache-2.0) and Visual Studio Code by Microsoft (MIT). See [NOTICE.txt](NOTICE.txt) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for preserved copyright and license notices. Third-party notices for upstream dependencies are in VS Code's `ThirdPartyNotices.txt` in `upstream/`, which the packaged app ships with the licenses of the packages it adds.

<sub>Not affiliated with Microsoft. Visual Studio Code is a trademark of Microsoft.</sub>
