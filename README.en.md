[Português](README.md) · **English**

<div align="center">

# Rusty

**A lightweight, native terminal emulator for Windows, written in pure Rust.**

Zero crates. Hand-written Win32 and GDI. No GPU, no COM, no webview, no async runtime.

[![Rust](https://img.shields.io/badge/Rust-edition%202021-b7410e?logo=rust&logoColor=white)](#architecture)
[![Windows](https://img.shields.io/badge/Windows-10%201809%2B%20%7C%2011-0078d4)](#installation)
[![Dependencies](https://img.shields.io/badge/dependencies-0%20crates-2ea043)](#why-rusty)
[![Binary](https://img.shields.io/badge/binary-%3C%201%20MB-8957e5)](#metrics)
[![License](https://img.shields.io/badge/license-MIT-blue)](#license)

Identity: rusted iron and forged, incandescent iron. A graphite background (`#16181D`) with a
rust-orange accent (`#E8743B`), in the default **Rusty Dark** theme.

[Installation](#installation) · [Gallery](#gallery) · [Features](#features) · [Metrics](#metrics) ·
[Architecture](#architecture) · [Configuration](#configuration) · [Mods](#luau-mods) · [Shortcuts](#main-shortcuts) ·
[Status](#status-and-roadmap) · [Português](README.md)

</div>

<p align="center">
  <img src="docs/screenshots/ui-chrome.png" width="820" alt="The Rusty window with the Rusty Dark theme: a single tab, PowerShell running git status and ls">
</p>

> **Project status:** under active development. The terminal runs end to end under Wine 9 on Linux,
> with automated tests and screenshots. Validation on real Windows 10/11 is still pending: the checklist
> is in [docs/WINDOWS-CHECKLIST.md](docs/WINDOWS-CHECKLIST.md). There is no release binary yet; build
> from source.

## Why Rusty

A Windows terminal that fits in a small file and doesn't pull anything else in:

- **Really small.** `rterm.exe` is about 0.85 MB. The three packages in the repository (`rterm`,
  `rusty-prompt` and `rusty-utils`) have no external dependencies: `[dependencies]` and
  `[build-dependencies]` are empty, and a script checks this in the gate.
- **Win32 by hand.** The bindings for `user32`, `gdi32`, `kernel32`, `imm32`, `dwmapi`, `shell32` and the
  console live in `src/sys/`. The project requires a `// SAFETY:` comment on every `unsafe` block.
- **No GPU, COM, DirectWrite, webview, async runtime or UI framework.** This is a project rule, not an
  accident. Rendering is GDI, with a back buffer and redraw of dirty lines only.
- **Pure, testable core.** `src/core/` (VT parser, grid, scrollback, layout, keyboard, search) has no
  `unsafe` and no Win32 calls, and the gate checks that. Almost all of it runs and is tested on Linux.
- **Built for daily use.** Tabs, splits, search, selection, full keyboard support for TUIs (vim, less, fzf,
  btop), PowerShell integration and a configuration TUI.

## Gallery

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-tabs.png" width="100%" alt="Tab bar with five tabs">
      <br><sub><b>Tabs</b> drawn in Rusty's own title bar. The orange dot marks activity in a background tab.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-splits.png" width="100%" alt="Two panes side by side, with the active pane marked by an orange ring">
      <br><sub><b>Splits</b>, horizontal and vertical. The active pane has a 2 px ring in the accent colour; the divider is 1 px.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-search.png" width="100%" alt="Floating search box showing the counter 3/12 and highlighted matches">
      <br><sub><b>Search</b> (<code>Ctrl+Shift+F</code>): floating box, counter, highlights and marks on the scrollbar.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-light.png" width="100%" alt="The Rusty window with the light theme, Rusty Light">
      <br><sub><b>Rusty Light</b>: the same layout in the light theme, with WCAG contrast figures (see <a href="docs/DESIGN.md">DESIGN.md</a>).</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-glyphs.png" width="100%" alt="Box drawing, blocks, Braille, sextants and Powerline separators drawn by Rusty">
      <br><sub><b>Native glyphs</b>: box drawing, blocks, Braille, sextants and Powerline are drawn by Rusty, without relying on the font.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-fallback.png" width="100%" alt="Directory listing with Japanese, Chinese and Korean file names rendered correctly">
      <br><sub><b>Font fallback</b>: Japanese, Chinese and Korean render without empty boxes, using Windows fonts requested on demand.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/m14-prompt-rusty.png" width="100%" alt="rusty prompt: arrow blocks for path, git, duration and error code, and the cursor on the line below">
      <br><sub><b>rusty-prompt</b> (default theme): blocks joined by arrows. Path and git always; duration and errors only when they matter.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/config-tui-main.png" width="100%" alt="rusty-config with the RUSTY pixel-art wordmark and the Font category">
      <br><sub><b>rusty-config</b>: the settings TUI, with the RUSTY wordmark, ten categories and search.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/config-tui-theme-picker.png" width="100%" alt="rusty-config theme picker with a live preview">
      <br><sub><b>Themes</b> in rusty-config: ten built-in themes, with a live preview before applying.</sub>
    </td>
    <td width="50%" valign="top"></td>
  </tr>
</table>

All screenshots are in [`docs/screenshots/`](docs/screenshots/). They were taken under Wine (with Xvfb on
Linux), from the Rusty window or from its GDI renderer. They show GDI's rendering, not that of a real
Windows machine.

## Features

Legend for the **Status** column: *ready* = implemented and tested in the development environment;
*validate* = implemented, but still to be checked on real Windows; *not on this branch* = exists in another
working branch, but is not here.

### Terminal core

| Feature | Status | Notes |
| --- | --- | --- |
| VT parser (Paul Williams' state machine) | ready | CSI, OSC, ESC and C1. 153 golden cases in `tests/golden/`, fuzzing with a fixed seed |
| 16, 256 and truecolor | ready | SGR `38`, `48` and `58`, in both the `;` and `:` forms |
| Alternate screen, bracketed paste, focus events | ready | Modes 47, 1047, 1049, 2004 and 1004 |
| Synchronized output and cursor styles | ready | Mode 2026 and DECSCUSR |
| Mouse: X10, 1000, 1002, 1003, SGR 1006, URXVT 1015, pixels 1016 | validate | Tested by script; real mouse only on Windows |
| Unicode: CJK width, combining marks and ZWJ | ready | Table generated by `build.rs` from the Unicode 16.0.0 data vendored in `data/`. Emoji are monochrome |
| Compact scrollback | ready | 100k lines of 80 columns with styles: ~3.5 MB measured. Limit from 0 to 1,000,000 lines |
| Reflow on resize | ready | Logical lines are preserved; reflow of large history is done in slices |
| Incremental search | ready | Highlights, counter up to 999+, search that crosses line breaks |
| Selection | ready | Drag, double and triple click, block selection with Alt; Shift forces selection in apps that use the mouse |
| OSC 0/2 (title), 7 and 9;9 (directory) | ready | A new tab inherits the current tab's folder |
| OSC 8 (hyperlinks) | ready | Links open only for `http`, `https`, `file` and `mailto` |
| OSC 52 (clipboard) | ready | Writing allowed by default; reading disabled by default |
| OSC 133 (prompt marks) | ready | Jump between prompts and copy the last command's output |
| OSC 9 and OSC 777 (notifications) | ready | A notice when a long command finishes while the window is unfocused |
| Kitty keyboard protocol | ready | Per-screen flag stack, as in the kitty protocol |
| Keyboard: AltGr, IME, function keys, numpad | validate | IME via imm32, loaded dynamically. 134 end-to-end key cases under Wine (`scripts/demo/check-keys.sh`) |
| win32-input-mode (`?9001`) | validate | Combined keys and PSReadLine get the whole key event |
| Images: kitty graphics protocol and sixel | validate | `[graphics] enabled` (on by default) and `memory_mb` (32 by default) |

### Window and interface

| Feature | Status | Notes |
| --- | --- | --- |
| Custom frame with tabs in the title bar | validate | Caption buttons are drawn by Rusty; Snap Layouts from the maximize button |
| Tabs | ready | Drag to reorder, overflow arrows, profiles `[profile.<name>]`, `Ctrl+Alt+1..9` selects |
| Splits H/V | ready | Focus by click and `Alt+arrows`, resize by keyboard and mouse, zoom (`Alt+Shift+Z`) |
| Themes | ready | Rusty Dark (default), Rusty Light, Campbell, and your own themes in `[themes.<name>]` |
| Font fallback | validate | Nerd Fonts, Segoe, CJK and symbols, requested on demand and fitted to the cell |
| Native glyphs | ready | 587 characters: box drawing, blocks, shadows, Powerline (U+E0B0 to U+E0BF), Braille and sextants |
| Overlay scrollbar | ready | 4 px at rest, 8 px with the mouse over it; hidden 1.2 s after the last scroll |
| Clickable links | ready | `Ctrl+click` on URLs and on `path:line:col`, with a configurable editor |
| Window icons | ready | `[window] icon = "rusted"` (default) or `"forged"` |
| Configuration hot reload | ready | Directory monitoring (`FindFirstChangeNotification`), no polling. An invalid config keeps the previous one |
| Command palette | ready | `Ctrl+Shift+P`: tabs, profiles, detected shells, WSL, SSH hosts and every action |
| Quake mode | validate | Global key (`toggle_quake`, no key by default) with configurable height, width and screen |
| Command suggestions | validate | With the Rusty prompt: the rest of the command dimmed and up to 10 commands already used |
| Drag and drop, window opacity | not implemented | Drag and drop is approved (`IDropTarget`) but not in the code yet |

### Shell and tools

| Feature | Status | Notes |
| --- | --- | --- |
| `rusty-config` | ready | TUI with ten categories, shortcut capture, search, and INI editing that keeps comments. Real interaction was not tested under Wine |
| `rusty-prompt` | ready | Git read directly from `.git`, without a `git` process. Themes `rusty`, `quiet`, `powerline`, `full` and `minimal` |
| `rusty-utils` | ready | 42 native Unix commands (`ls`, `grep`, `sed`, `find`, `diff`, `less`...), without WSL, MSYS or third-party binaries |
| PowerShell integration | validate | `shell/rusty-init.ps1`: OSC 133 and 7, PSReadLine with prediction, `z` by frecency. Not yet run on Windows |
| Per-user installer | validate | No administrator and no COM. Start Menu shortcut, "Open in Rusty" in Explorer, optional PATH |
| Windows 11 default terminal | not supported | Requires the COM handoff interface, which the project does not use. See [docs/INSTALL.md](docs/INSTALL.md) |

### Robustness

| Feature | Status | Notes |
| --- | --- | --- |
| Crash log | validate | The panic hook writes `%LOCALAPPDATA%\Rusty\crash.log` and shows a dialog with the path |
| Back-pressure on ConPTY output | ready | Queue capped at 1 MiB; the UI keeps responding during an output flood |
| Paste without freezing | ready | Writing to the child process and reading the clipboard run on separate threads |
| Safe paste | ready | Several lines: shows the text and asks (`Enter` pastes, `Esc` cancels). One line: waits for your `Enter`. `[clipboard] safe_paste` |
| Stress tests | ready | 28 core tests and 14 window tests, with fixed seeds (`scripts/stress.sh` runs the full sizes) |
| No timers with the window idle and unfocused | ready | Measured under Wine: no `WM_TIMER` over 10 s idle |

## Metrics

The numbers come from [BENCHMARKS.md](BENCHMARKS.md), [PROGRESS.md](PROGRESS.md) and
[docs/HANDOFF.md](docs/HANDOFF.md). **Almost all window measurements were taken under Wine 9 (with Xvfb
on Linux).** Wine includes its own DLLs and console, so the values are not those of a real Windows
machine. The targets are those in [PLAN.md](PLAN.md).

| Metric | Target | Measured | Environment | Status |
| --- | --- | --- | --- | --- |
| Idle RAM, 1 tab (net working set) | < 10 MB | 7,312 KB net (≈ 7.3 MB); raw private 11,784 KB | Wine, M11B | within the target under Wine |
| RAM, 4 tabs × 2 panes | < 25 MB | ~20.6 MB net | Wine, measured at M8 | within; not re-measured since |
| Startup to first frame | < 50 ms | median 68 ms, p95 74 ms | Wine, from `main` to the first `WM_PAINT` | above the target under Wine (~43 ms come from Wine itself) |
| Key-to-pixel latency | < 10 ms | median 1.8 ms, p95 2.1 ms | Wine + Xvfb, 94 samples | within the target under Wine |
| UI ping while typing with 30 MB of output | UI never freezes | p99 0.84 ms, max 1.0 ms | Wine, M11B | within |
| `type` of 100 MB, end to end | no freezing | ~4.5 s (~22 MB/s) | Wine; limited by Wine's conhost | does not represent real Windows |
| Core throughput (no window) | — | 100 MB in ~0.42 s; ASCII ~252 MB/s | native Linux, M11A | core measurement |
| 30 s flood (release) | — | ~84 MiB/s; ping p95 4.2 ms; private memory stable | Wine, `scripts/stress.sh` | stress test |
| Idle CPU, unfocused | ~0% | no `WM_TIMER`; 60 ms of CPU over 10 s, including startup | Wine | within |
| `rterm.exe` (release) | < 1 MB | 858,624 bytes | cross release build, 2026-12-04 (std rebuilt without backtrace) | within (hard limit 1,048,576) |
| `rusty-prompt print` | — | ~2.7 ms (normal repo); ~12 ms (30k files) | Linux | see [docs/PROMPT.md](docs/PROMPT.md) |

Tests: about 1,270 `#[test]` attributes in the workspace (static count), 153 golden cases and 42 stress
tests. The gate's tests run natively and under Wine.

**What only real Windows can prove:** ConPTY and `ResizePseudoConsole` for real (under Wine,
`ResizePseudoConsole` does nothing), absolute RAM and startup, IME, AltGr, mixed DPI, Snap Layouts, the
DWM shadow, and the PowerShell scripts (`install.ps1`, `bench.ps1`, `verify.ps1`), which have not yet been
run on a real Windows machine. The full checklist is in [docs/WINDOWS-CHECKLIST.md](docs/WINDOWS-CHECKLIST.md).

## Architecture

The central rule: everything that is logic (parser, grid, layout, keyboard, configuration) lives in
`src/core/`, pure and without `unsafe`. The Win32 layer only moves bytes and pixels.

```mermaid
flowchart LR
    shell["child shell: cmd, pwsh, powershell"]
    subgraph platform["src/platform and src/sys: Win32, GDI, ConPTY"]
        pty["pty.rs: ConPTY and read thread"]
        win["window.rs: messages, DPI, tabs, splits"]
        render["render.rs: GDI, back buffer, dirty lines"]
    end
    subgraph core["src/core: pure, no unsafe, no Win32"]
        vt["vt: parser and handler"]
        grid["grid.rs: 8-byte cells"]
        sb["scrollback.rs: compacted history"]
        input["input.rs: keys and mouse to bytes"]
        layout["layout.rs and chrome.rs: tabs, splits, geometry"]
    end
    shell <-->|ConPTY| pty
    pty -->|output bytes| vt
    vt --> grid
    grid --> sb
    grid -->|snapshot| render
    render -->|BitBlt| screen["window"]
    layout --> win
    win -->|keys and mouse| input
    input -->|bytes| pty
```

Each split pane is its own session (ConPTY, parser and grid). The layout decides focus and where each grid
is drawn.

```text
src/
  main.rs            arguments and modes: window, --headless, --screenshot, --measure-ram
  lib.rs             the rterm crate (core + platform)
  core/              pure: no unsafe, no Win32 (the gate checks it)
    vt/              parser (Paul Williams), handler, OSC, kitty, cwd
    grid.rs          8-byte cells, cursor, modes; grid/ with marks and reflow
    scrollback.rs    compacted old lines
    input.rs         keyboard and mouse as sequences
    selection.rs, search.rs, layout.rs, chrome.rs
    config.rs        key = value, sections, default shortcuts
    settings/        schema for the rusty-config TUI
    width.rs, glyphs.rs, fallback.rs
  platform/          Win32: window, render, pty, keyboard, mouse, fonts, shell, watch, crash
    window/          tabs, panes, links, search, scrollbar, shell integration
  sys/               extern "system" bindings written by hand (user32, gdi32, kernel32, imm32...)
  bin/rusty-config.rs + bin/rusty_config/   settings TUI
prompt/              rusty-prompt (own package, zero crates)
utils/               rusty-utils (multi-call Unix commands, zero crates)
shell/               rusty-init.ps1 (PowerShell integration)
build.rs + data/     Unicode width table generated without dependencies
tests/               integration, fuzz and stress tests; tests/golden/ with *.in and *.out
scripts/             gate, benchmarks, installer, screenshots
docs/                design, installation, shortcuts, configuration, Windows checklist
```

Reference documents: [PLAN.md](PLAN.md) (plan and targets), [docs/DESIGN.md](docs/DESIGN.md) (interface),
[docs/ENVIRONMENT.md](docs/ENVIRONMENT.md) (development environment and build decisions).

## Installation

A test pre-release is available under [Releases](#releases). To install, use the `.msi` from the release (double-click). To build and install from source:

Requirements: Windows 10 1809 or later (or Windows 11) and a stable Rust toolchain (rustup).

```powershell
cargo build --release
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1 -AddToPath
```

The published packages are ~17% smaller than this plain build: the release scripts rebuild the standard
library without its backtrace code (`cargo_release` in `scripts/lib.sh`, `Invoke-CargoRelease` in
`scripts\lib.ps1`; see [docs/ENVIRONMENT.md](docs/ENVIRONMENT.md), "Passe de tamanho E").

The installer is per-user: it does not ask for administrator rights, does not use COM, and everything goes
into `%LOCALAPPDATA%` and `HKCU`. It creates the Start Menu shortcut and the "Open in Rusty" entry in
Explorer. The options (`-Desktop`, `-Icon rusted|forged`, `-PromptProfile`, `-NoUtils`...) and the
uninstaller `scripts\uninstall.ps1` are described in [docs/INSTALL.md](docs/INSTALL.md).

On Linux, `rterm` only prints a message saying the terminal runs on Windows. Development uses
cross-compilation to `x86_64-pc-windows-gnu` with Wine (see [Build and tests](#build-and-tests)).

## Releases

The binaries are on the [Releases](https://github.com/j-carv/rusty-terminal/releases) page. Each release has:

- `rusty-<version>-windows-x64.msi`: **the recommended installer.** Double-click (or `msiexec /i ... /qn` for silent).
  It is per-user, needs no administrator, shows up under "Apps" so it can be uninstalled, and upgrades over the previous
  version. It installs to the same folder as `install.ps1` (`%LOCALAPPDATA%\Programs\Rusty`). Details in
  [docs/INSTALL.md](docs/INSTALL.md).
- `rusty-<version>-windows-x64.zip`: the program folder, with `rterm.exe`, `rusty-config.exe`, `rusty-prompt.exe`,
  `rusty-utils.exe`, `scripts\install.ps1` (for those who prefer PowerShell), the documentation and `VERSION.txt`.
- `rterm.exe`: the terminal alone, for those who do not want the full package.
- `SHA256SUMS.txt`: the checksums of the files above.

Direct link to a file, following the pattern `…/releases/download/v<version>/<file>`, for example:
`https://github.com/j-carv/rusty-terminal/releases/download/v0.1.0-alpha.1/rusty-0.1.0-alpha.1-windows-x64.zip`.

To check a download, compare its hash with `SHA256SUMS.txt`: `sha256sum -c SHA256SUMS.txt` (Linux or Git Bash), or
`Get-FileHash -Algorithm SHA256 <file>` in PowerShell.

**Pre-release:** version `0.1.0-alpha.1` is marked as a pre-release. The build was validated under Wine 9; validation
on real Windows is still pending (see the [checklist](docs/WINDOWS-CHECKLIST.md)). The license is MIT (see
[License](#license)). Tags with `-alpha`, `-beta` or `-rc` are published as pre-releases. The change history is in
[CHANGELOG.md](CHANGELOG.md) and the publishing process in [docs/RELEASING.md](docs/RELEASING.md).

## Configuration

The default file is `%APPDATA%\Rusty\rusty.conf`. `--config <file>` uses another path.

1. Copy [`config.example.ini`](config.example.ini) to `%APPDATA%\Rusty\rusty.conf`. It lists every option
   with its default value and explains the syntax.
2. Edit by hand, or open the TUI with `Ctrl+,` in Rusty or with `rusty-config` in any terminal (on PATH only
   with `install.ps1 -AddToPath`; otherwise by the full path of `rusty-config.exe` in the install folder). The TUI
   writes the file and keeps the comments (guide in [docs/CONFIG-TUI.md](docs/CONFIG-TUI.md)).
3. Save: Rusty reloads the file by itself. An error on any line rejects the whole file, the previous
   configuration stays in effect, and the error goes to the log.

```ini
[font]
family = "Cascadia Mono"
size = 12
antialias = "grayscale"  # grayscale, cleartype or none

[window]
icon = "rusted"          # or "forged"

[colors]
theme = "rusty-dark"     # rusty-dark, rusty-light, campbell or [themes.<name>]

[scrollback]
lines = 10000

[shell]
program = "auto"         # pwsh.exe, then powershell.exe, then cmd.exe

[keys]
ctrl+shift+n = new_tab   # chord = action; "none" removes a default shortcut
```

Sections: `font`, `window`, `scrollback`, `cursor`, `colors`, `mouse`, `clipboard`, `keys`, `shell` and
`shell_integration`, plus `[themes.<name>]` and `[profile.<name>]`.

## Luau mods

Rusty runs mods written in Luau: a folder with `mod.ini` and `init.luau`, a sandbox, memory and time limits, and
permissions declared in the manifest. The engine is only loaded when a mod is enabled.

- **[Getting-started guide](docs/MODDING.en.md)**: your first mod in 5 minutes, the `mod.ini` reference, events, API, safety and recipes.
- **[Templates](docs/mods-template/)**: the `hello` mod, the same one the guide uses.
- **[Specification](docs/MODS.md)**: the technical contract, with decisions and open questions (in Portuguese).

> Status: the engine, the host and the API are in the code and tested. Wiring into the window (`[mods] enabled`, events
> and requests) arrives in the next integration.

## Main shortcuts

Defaults from `src/core/config.rs`. All of them can be changed in the `[keys]` section.

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+T` / `Ctrl+Shift+W` | new tab / close pane |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | next / previous tab |
| `Ctrl+Alt+1` to `9` | select tab |
| `Ctrl+Shift+1` to `9` | new tab with the matching profile |
| `Alt+Shift+Plus` / `Alt+Shift+Minus` | split vertically / horizontally |
| `Alt+arrows` | move focus between panes |
| `Alt+Shift+arrows` | resize the pane |
| `Alt+Shift+Z` | zoom the pane (fills the tab) |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | copy / paste (`Ctrl+Insert` and `Shift+Insert` also work) |
| `Ctrl+C` | copies if there is a selection; otherwise sends `^C` (`smart_ctrl_c`) |
| `Ctrl+Shift+F` | search in the pane |
| `Ctrl+Plus` / `Ctrl+Minus` / `Ctrl+0` | larger / smaller / reset font |
| `Ctrl+,` | open `rusty-config` |
| `Ctrl+Shift+P` | command palette: every command, tab and profile by name, with its key beside it; also opens detected shells, WSL and the hosts of `~/.ssh/config` |
| `Shift+PageUp` / `Shift+PageDown` | scroll one page |
| `Ctrl+Shift+Home` / `Ctrl+Shift+End` | top / bottom of history |
| `Ctrl+Shift+Up` / `Ctrl+Shift+Down` | previous / next prompt (OSC 133) |
| `Ctrl+Shift+O` | copy the output of the last command |
| `Ctrl+click` | open the link or path under the pointer |

Right-click opens the context menu, drawn with the theme (copy, paste, find, split the pane, tabs, settings; over
a link, open and copy the link); right-click on a tab opens the tab's menu (move, close, close the others); the Menu key
opens the same menu at the text cursor. `[mouse] right_click` swaps the menu for direct copy/paste
(`copy_or_paste`), paste only (`paste`) or nothing (`none`). In a program that uses the mouse (vim, tmux),
`Shift` hands the mouse back to the terminal.

## Unix commands and prompt

**`rusty-utils`** is a multi-call binary with 42 commands: `ls`, `cat`, `grep`, `sed`, `find`, `xargs`,
`diff`, `less`, `tree` and others. It is installed with hard links (`ls.exe`, `grep.exe`...), and Rusty's
tabs put the `bin\` folder at the front of PATH. The full list and the differences from GNU are in
[docs/UNIX.md](docs/UNIX.md). `grep` uses its own regex engine, without catastrophic backtracking. The
differential tests against GNU coreutils 9.4 run on Linux.

**`rusty-prompt`** is Rusty's prompt. The default theme is blocks joined by arrows: path, git with
counters, duration only above 2 s and error code only when it is non-zero, with `❯` on the line below. The
`quiet` (one line, no backgrounds), `powerline`, `full` and `minimal` themes are described in [docs/PROMPT.md](docs/PROMPT.md). The PowerShell integration
(`shell/rusty-init.ps1`) has not yet been tested on real Windows.

## Build and tests

**Linux gate (cross-compile + Wine), `scripts/verify.sh`:** release build for Windows, native and Wine
tests, clippy with `-D warnings`, `fmt`, dependency check, RAM check, `.exe` size check, parity check with
the PowerShell scripts, and core purity check.

```sh
rustup target add x86_64-pc-windows-gnu   # and install mingw-w64 and wine (Wine 9 in development)
cargo test                                # core and golden, native
scripts/verify.sh                         # the full gate
```

Details of the environment, the Wine prefix and displays are in [docs/ENVIRONMENT.md](docs/ENVIRONMENT.md).

**Native Windows gate, `verify.ps1`:** runs the same steps (written for Windows PowerShell 5.1 and
PowerShell 7; not yet run on a real Windows machine).

```powershell
.\verify.ps1          # build, tests, clippy, fmt, dependencies, RAM and size
.\scripts\bench.ps1   # appends one line to BENCHMARKS.md
```

Other scripts: `scripts/bench.sh` and `bench-*.sh` (measurements), `scripts/stress.sh` (stress),
`scripts/check-ram.sh` (RAM limit, in `scripts/ram-limits.txt`), `scripts/screenshot.sh` (screenshot under
Wine) and `scripts/demo/` (demos and end-to-end keyboard tests).

Command-line options of `rterm.exe`:

| Option | Effect |
| --- | --- |
| `--cwd <folder>` | starting folder of the shell |
| `--cmd <command line>` | command for the tab (instead of the configured shell) |
| `--size COLSxROWS` | initial window size, in cells |
| `--tab <command line>`, `--split right=<cmd>` / `down=<cmd>` | extra tabs and splits at startup |
| `--config <file>` | another configuration file |
| `--headless` | runs ConPTY and the parser without a window and prints the grid (`--timeout-ms` limits the wait) |
| `--screenshot <bmp>` | renders the grid off-screen and saves a BMP |
| `--measure-ram <ms>` | prints the working set after N ms idle (used by `check-ram`) |

## Status and roadmap

Current milestone: **M10** (TUI polish). The full plan is in [PLAN.md](PLAN.md); the log of each milestone
is in [PROGRESS.md](PROGRESS.md); known blockers are in [BLOCKED.md](BLOCKED.md).

| Milestone | Content | Status |
| --- | --- | --- |
| M0 | skeleton and gate | done |
| M1 | headless ConPTY | done; `ResizePseudoConsole` does not work under Wine, to be validated on Windows |
| M2 | VT parser and grid | done (pure core) |
| M3 | window and GDI rendering | done |
| M4 | full keyboard | done; validate IME, AltGr, vim, less and fzf |
| M5 | mouse, selection and clipboard | done; validate mouse, DPI and clipboard |
| M6 | scrollback and search | done |
| M7 | tabs | done |
| M8 | splits | done; validate `ResizePseudoConsole` for each pane |
| M9 | configuration, themes, shortcuts and hot reload | done |
| M10 | TUI polish | in progress: clickable OSC 8 and font fallback are ready; validate nvim, btop, lazygit and helix |
| M11 | performance | done (parts A and B), measured under Wine; startup above target |
| M12 | installation and robustness | partial |
| M13 | Unix commands (`rusty-utils`) | done; the PowerShell installation scripts have not been run |
| M14 | prompt and integration | prompt ready; PowerShell integration not yet run |

**Mods in Luau:** phase 1 is in the code (engine, events, `rusty.action`, `rusty.pane.send_text`, `rusty.notify`,
`rusty.store`). Phase 2b (palette, status bar, timers, regex and the mods' `[setting.*]` settings) does not exist
yet; the examples in `docs/mods-examples/` were written for it and, apart from `hello`, do not run today
(see [docs/MODDING.en.md](docs/MODDING.en.md), section 9.1).

Work happens on the `develop` branch; `main` only receives what is ready.

**Main next step:** run the [real Windows validation checklist](docs/WINDOWS-CHECKLIST.md) (items `W-x.y`),
which covers `verify.ps1`, `bench.ps1`, the installer, keyboard, IME, DPI, and the tools vim, less, fzf,
nvim, btop, lazygit and helix.

## How the project is developed

Rusty is developed autonomously by AI agents (Claude), in short sessions, with the state kept in the
repository itself:

- **[PLAN.md](PLAN.md)** defines the targets, measured by script, and the milestones, in order.
- **[CLAUDE.md](CLAUDE.md)** holds the project rules: no dependencies outside [DEPS.md](DEPS.md), no GPU,
  COM or async, `unsafe` only in `src/sys/` and `src/platform/` with `// SAFETY:`, no Win32 in the core, no
  test weakened to make the gate pass, and one commit per task, only with a green gate.
- **[PROGRESS.md](PROGRESS.md)** is the log per milestone; **[BLOCKED.md](BLOCKED.md)** records what got stuck
  and why; **[BENCHMARKS.md](BENCHMARKS.md)** keeps the measurement history.
- **[docs/HANDOFF.md](docs/HANDOFF.md)** is the orchestration log across sessions.

What an agent cannot prove on its own (a real Windows window, the feel of latency, the interaction with IME)
is marked as pending, rather than reported as done.

## Contributing

Before any change:

1. Read [CLAUDE.md](CLAUDE.md) and [PLAN.md](PLAN.md).
2. Do not add dependencies. A proposal goes to [BLOCKED.md](BLOCKED.md) and needs approval in
   [DEPS.md](DEPS.md).
3. Keep `src/core/` free of `unsafe` and Win32. Any `unsafe` outside it needs a `// SAFETY:` comment.
4. Run the gate for your environment (`scripts/verify.sh` or `.\verify.ps1`) and keep it green.
5. Reports from Windows validation cite the checklist item, in the form `[windows] W-x.y`
   (see [docs/WINDOWS-CHECKLIST.md](docs/WINDOWS-CHECKLIST.md)).

Do not loosen RAM limits, do not delete tests, and do not raise the limit in `scripts/ram-limits.txt`.

## License

[MIT](LICENSE). The vendored Luau in `vendor/luau/` has its own license (MIT, `vendor/luau/LICENSE.txt` and
`lua_LICENSE.txt`), and the Unicode data in `data/` is under the Unicode license.

## Acknowledgements

- **Paul Williams**, for the VT parser state machine ([vt100.net](https://vt100.net/emu/dec_ansi_parser)),
  which is the basis of `src/core/vt/parser.rs`.
- **Kovid Goyal** and the **kitty** project, for the keyboard protocol specification, implemented in
  `src/core/vt/kitty.rs`.
- **The Unicode Consortium**, for the data vendored in `data/` (Unicode 16.0.0, © Unicode, Inc.), which
  generates the width table.
- **GNU coreutils**, used only as a reference in the differential tests of `rusty-utils`.
- **The Wine project**, which makes it possible to test the Windows build on Linux.
