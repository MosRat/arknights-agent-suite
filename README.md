# Arknights Agent Suite (`arknights-agent-suite`)

English | [简体中文](README.zh-CN.md)

[![CI](https://github.com/MosRat/arknights-agent-suite/actions/workflows/ci.yml/badge.svg)](https://github.com/MosRat/arknights-agent-suite/actions/workflows/ci.yml)
[![Release](https://github.com/MosRat/arknights-agent-suite/actions/workflows/release.yml/badge.svg)](https://github.com/MosRat/arknights-agent-suite/releases/latest)
[![Stage data](https://github.com/MosRat/arknights-agent-suite/actions/workflows/stage-data.yml/badge.svg)](https://github.com/MosRat/arknights-agent-suite/releases/tag/stage-data)
[![Intel data](https://github.com/MosRat/arknights-agent-suite/actions/workflows/intel-data.yml/badge.svg)](https://github.com/MosRat/arknights-agent-suite/releases/tag/intel-data)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

An **MIT-licensed Rust toolkit and MCP server** for the Windows PC client of *Arknights*. Through `arknights-mcp`, an AI agent can navigate menus, observe logical map tiles and battle frames from the same capture, execute confirmed deployments/skills/retreats with exact 1× frame stepping, distill recorded traces into `frame_exact` plans, and replay them with zero frame drift.

## Key Features

- **Single-Stream Capture & Logical Frame Clock**: Combines Windows Graphics Capture (WGC) with embedded `fp24` cost-bar analysis to provide battle state, logical frame counters, and 3D tile projection from a single frame stream.
- **28 MCP Tools & 4 Resources**: Supports `stdio`, loopback Streamable HTTP (`--http`, with mandatory Bearer token auth and anti-CSRF/DNS-rebinding guards), and `--proxy` bridging — enabling **one UAC elevation shared across multiple clients** plus concurrent `session_abort`. Includes offline static intelligence tools (`intel_stage`, `intel_coverage`, `intel_operator`, `intel_enemy`, `intel_search`), range/preview screenshot overlays, compact/conditional state polling, player squad profiles (`squad_profile_get`/`squad_profile_update`) with atomic batch binding (`squad_bind_batch`), and an installable [Agent Skill](skills/arknights-mcp/SKILL.md).
- **Menu-to-Battle Workflow**: Attach without a preset stage, inspect normalized `ui_grid` overlays, click menus with `ui_click`, load stages dynamically via `session_set_stage`, enter battle with `stage_enter`, restart with `stage_restart`, and verify replays via structured `ReplayReport`.
- **Click-Through Win32 Game HUD**: Lightweight translucent overlay pinned to the top-left of the game window. Does not steal focus, passes mouse/touch clicks through, stays excluded from per-window WGC capture, and displays live status plus the latest 8 tool calls.
- **Standalone MIT Map Data + MAA Compatible**: Weekly automated packaging of upstream MIT map data into a compact ~247 KiB gzipped bundle (`sync-data`), while remaining fully compatible with an existing local MAA `resource/` directory.
- **Low Memory Overhead**: Uses Microsoft `mimalloc` by default for the MCP executable (optional `--no-default-features` to use the system allocator) with on-demand per-stage map decoding.

---

## Quick Start

### 1. Download or Build

Download `arknights-mcp-windows-x86_64.zip` (or `arknights-mcp-linux-x86_64-musl.tar.gz` for offline plan validation) from [GitHub Releases](https://github.com/MosRat/arknights-agent-suite/releases/latest), or build from source:

```powershell
cargo build --release -p arknights-mcp
.\target\release\arknights-mcp.exe --help
```

### 2. Sync MIT Map Data (or Use Local MAA Resources)

Sync the standalone MIT stage bundle into your local user cache without installing MAA:

```powershell
.\target\release\arknights-mcp.exe sync-data --manifest-url https://github.com/MosRat/arknights-agent-suite/releases/download/stage-data/manifest.json
# Optional: sync the filtered combat intelligence pack (stages/waves/routes/operators/enemies)
.\target\release\arknights-mcp.exe sync-intel --manifest-url https://github.com/MosRat/arknights-agent-suite/releases/download/intel-data/manifest.json
```

If you already have MAA installed, you can point `--data-dir` or `ARKNIGHTS_DATA_DIR` to its `resource/` directory instead. Lookup precedence is: tool argument `data_dir` → `--data-dir` → `ARKNIGHTS_DATA_DIR` → per-user cache directory.

### 3. Run the Elevated Resident Server (Single UAC, Multi-Client)

On the interactive Windows desktop running *Arknights*:

```powershell
$exe = (Resolve-Path '.\target\release\arknights-mcp.exe').Path
$tokenFile = Join-Path $env:LOCALAPPDATA 'arknights-mcp.token'
Start-Process -Verb RunAs -FilePath $exe -ArgumentList "--http 127.0.0.1:2607 --token-file `"$tokenFile`""
```

- **Streamable HTTP clients** (Antigravity, Codex, Claude Code, Cursor): connect to `http://127.0.0.1:2607/mcp` with the Bearer token from the token file.
- **stdio-only clients**: launch the same binary with `--proxy http://127.0.0.1:2607/mcp --token-file <TOKEN_FILE>`.
- **Read-only local trial**: launch `arknights-mcp.exe --read-only` over `stdio`.

See [MCP Usage Guide](docs/MCP_USAGE.md) for client configuration snippets, tool reference, menu navigation, HUD checks, and live memory sampling commands; see [Agent Playbook](docs/AGENT_PLAYBOOK.md) for the recommended low-token lookup and battle loop, and [Intel Evaluation Report](docs/INTEL_EVAL_REPORT.md) for benchmarks.

---

## Workspace Crates

| Crate | Role |
| --- | --- |
| `arknights-frame-ops` | Cross-platform offline action planning (keyboard, mouse, touch, timing steps) |
| `arknights-frame-win32` | Game window discovery, FPS / UI scale / keybinding detection, foreground scancode & touch execution |
| `arknights-observe` | WGC capture, `fp24` frame clock, standalone MIT stage packs / filtered intel packs / MAA resources, 3D tile projection, overlay PNGs |
| `arknights-plan` | `frame_exact` plan parser, static linter (MAA Copilot compatible), trace distillation, replay report types |
| `arknights-runtime` | Revision tracking, field roster, confirmation barriers, 1× frame stepper, menu navigation, restart & replay |
| `arknights-mcp` | 28 MCP tools & 4 resources over stdio / loopback HTTP / proxy, Win32 HUD, JSONL audit, player squad profiles, `pack-data`/`sync-data` & `pack-intel`/`sync-intel` |

---

## Win32 Game HUD

On Windows, `--http` enables the top-left overlay HUD by default (`--no-hud` disables it; `stdio` enables it with `--hud`; `--proxy` inherits the HTTP server's HUD):

- Automatically detects a visible game window and shows `waiting attach` before `session_attach`.
- Follows the attached game window's top-left client area and DPI, showing mode, stage, revision, logical frame, and the 8 most recent tool calls (`▶` running → `✓` / `◌` / `✗` / `!` in place).
- Stays directly above the game window in Z-order when unfocused (naturally covered by apps placed over the game) and hides when the game is minimized or closed.

---

## Menu Navigation & Stage Entry

1. Attach from the lobby or stage select screen with `session_attach({})`.
2. Call `observe_screen({"overlay": "ui_grid"})` to read normalized `[0..1, 0..1]` button coordinates (pass `save_path` to save PNG to disk, or `include_image: false` to omit inline image data).
3. Navigate with `ui_click`, load the chosen stage map via `session_set_stage`, and enter battle with `stage_enter` (automatically resets the clock and pauses at `1x_paused`).
4. Record actions, export a `frame_exact` plan with `trace_export_plan`, and replay it with `plan_replay`.

---

## Diagnostic Examples & CLI

```powershell
# Preview deployment gesture steps offline
cargo run --example deploy_dry_run

# Inspect CN registry keybindings, UI scale, and visible game windows (Windows)
cargo run -p arknights-frame-win32 --example inspect_client

# Read-only probe and export an annotated PNG from a live game window
cargo run -p arknights-observe --example observe_probe -- (Get-Process Arknights | Select-Object -First 1).Id --stage main_01-07 --slots 8 --max-width 1280 --png observation.png

# Dry-run or execute a frame_exact plan replay (omit --dry-run for live execution)
cargo run -p arknights-runtime --example replay_plan -- --plan plan.json --region cn --slots 8 --bind-slot "0=桃金娘" --dry-run --report preview.json

# Inspect detected FPS and local wait-timer jitter (Windows)
cargo run -p arknights-frame-win32 --example frame_rate -- (Get-Process Arknights | Select-Object -First 1).Id cn
cargo test --release -p arknights-frame-win32 measure_wait_jitter -- --ignored --nocapture
```

---

## Using as a Rust Library

Add `arknights-frame-ops` and `arknights-frame-win32` as path dependencies. Coordinates are physical client-area pixels with the origin at the top-left corner:

```rust
use arknights_frame_ops::{Action, FrameAdvance, Point, Timing};
use arknights_frame_win32::{detect_frame_rate, execute, Bindings, Region};

fn select_operator(game_pid: u32, target: Point) -> std::io::Result<()> {
    let rate = detect_frame_rate(game_pid, Region::China)?;
    let timing = Timing::default().with_detected_fps(rate.fps);
    execute(game_pid, Action::PauseSelect(target), timing, Bindings::default())
}

fn advance_from_pause(game_pid: u32) -> std::io::Result<()> {
    execute(game_pid, Action::Advance(FrameAdvance::Ms33), Timing::default(), Bindings::default())
}
```

| Intent | Rust API |
| --- | --- |
| Toggle pause on press or release | `PressPause`, `ReleasePause` |
| Toggle battle speed | `ToggleSpeed` |
| Step frames and re-pause | `Advance(Ms16 / Ms33 / Ms166 / Custom(duration))` |
| Skill or retreat on selected operator | `Selected(Skill / Retreat)` |
| Click operator and act while running | `OneClick(point, Skill / Retreat)` |
| Select, skill, retreat, or switch view while paused | `PauseSelect(point)`, `Paused(point, Skill / Retreat)`, `SwitchView(point)` |
| Deploy operator or click menu UI | `Deploy(DeployParams)`, `UiClick(point)` |

---

## Building & Testing

- `arknights-mcp` enables `mimalloc` by default (binary entrypoint only); pass `--no-default-features` to build with the system allocator.
- Run workspace checks locally:

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
python .github/hygiene.py
```

---

## License

Released under the [MIT License](LICENSE). WGC / `fp24` modules are selectively adapted from the MIT-licensed `ArknightsCostBarRuler`, standalone map packs are built from the MIT-licensed `yuanyan3060/Arknights-Tile-Pos`, and the default executable allocator uses Microsoft's MIT-licensed `mimalloc`. See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for full attribution.
