# 明日方舟 Agent 工具集 (`arknights-agent-suite`)

[English](README.md) | 简体中文

[![CI](https://github.com/MosRat/arknights-agent-suite/actions/workflows/ci.yml/badge.svg)](https://github.com/MosRat/arknights-agent-suite/actions/workflows/ci.yml)
[![Release](https://github.com/MosRat/arknights-agent-suite/actions/workflows/release.yml/badge.svg)](https://github.com/MosRat/arknights-agent-suite/releases/latest)
[![Stage data](https://github.com/MosRat/arknights-agent-suite/actions/workflows/stage-data.yml/badge.svg)](https://github.com/MosRat/arknights-agent-suite/releases/tag/stage-data)
[![Intel data](https://github.com/MosRat/arknights-agent-suite/actions/workflows/intel-data.yml/badge.svg)](https://github.com/MosRat/arknights-agent-suite/releases/tag/intel-data)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

面向《明日方舟》Windows PC 客户端的 **MIT 开源 Rust 工具集与 MCP 服务**。通过 `arknights-mcp`，AI Agent 可以在同一份画面上完成关外导航、逻辑格与战斗帧观测、经确认的部署/技能/撤退与 1 倍速精确控帧，并将录制 Trace 提炼为 `frame_exact` 配置在新局零漂移复刻。

## 核心特性

- **单流捕获与逻辑帧时钟**：基于 Windows Graphics Capture（WGC）与内嵌 `fp24` 费用条分析，在同一帧画面上同步提供战斗态、逻辑帧与 3D 地图投影。
- **28 个 MCP 工具 + 4 个资源**：原生支持 `stdio`、回环 Streamable HTTP（`--http`，强制 Bearer Token 与防 CSRF/DNS 重绑定）及 `--proxy` 桥接，实现**一次 UAC 提权、多客户端常驻复用**与跨连接并发急停（`session_abort`）；内置离线情报查询（`intel_stage`、`intel_coverage`、`intel_operator`、`intel_enemy`、`intel_search`）、干员攻击范围与待部署预览叠加层、紧凑/增量状态观测、玩家编队档案与原子批量绑定（`squad_profile_*`、`squad_bind_batch`），并附带标准可安装 [Agent Skill](skills/arknights-mcp/SKILL.md)。
- **关外导航到战内复刻闭环**：支持无关卡附着、`ui_grid` 归一化网格、`ui_click`、`session_set_stage`、`stage_enter`、`stage_restart` 与 `plan_replay` 逐动作复刻报告。
- **Win32 左上角跟随浮窗（HUD）**：纯 Win32 透明鼠标穿透浮窗，不抢前台焦点、不遮挡点击命中、不污染 WGC 单窗口抓图，实时显示运行模式、关卡、帧号与最近 8 次调用日志。
- **独立 MIT 地图包 + MAA 兼容**：每周自动打包上游 MIT 地图数据为约 **247 KiB** 单文件压缩包，一行命令 `sync-data` 同步；同时也完全兼容本机已有 MAA `resource/` 目录。
- **低内存开销**：`arknights-mcp` 默认启用 MIT `mimalloc` 全局分配器（可选 `--no-default-features` 切回系统分配器），地图包按关按需解码。

---

## 快速上手

### 1. 获取二进制

从 [GitHub Releases](https://github.com/MosRat/arknights-agent-suite/releases/latest) 下载 `arknights-mcp-windows-x86_64.zip`（或用于离线校验的 `arknights-mcp-linux-x86_64-musl.tar.gz`），或从源码构建：

```powershell
cargo build --release -p arknights-mcp
.\target\release\arknights-mcp.exe --help
```

### 2. 同步 MIT 地图数据（或复用本机 MAA）

无需安装 MAA，直接拉取仓库自动维护的 MIT 地图包至本地用户缓存目录：

```powershell
.\target\release\arknights-mcp.exe sync-data --manifest-url https://github.com/MosRat/arknights-agent-suite/releases/download/stage-data/manifest.json
# 可选：同步筛选后的关卡/干员/敌人情报包
.\target\release\arknights-mcp.exe sync-intel --manifest-url https://github.com/MosRat/arknights-agent-suite/releases/download/intel-data/manifest.json
```

如本机已有 MAA，也可跳过同步，直接通过 `--data-dir` 或环境变量 `ARKNIGHTS_DATA_DIR` 指向其 `resource/` 目录。MCP 查找顺序为：`工具参数 data_dir` → `--data-dir` → `ARKNIGHTS_DATA_DIR` → 用户缓存目录。

### 3. 启动常驻高权限服务（一次 UAC，多客户端复用）

在游戏所在的 Windows 交互桌面运行：

```powershell
$exe = (Resolve-Path '.\target\release\arknights-mcp.exe').Path
$tokenFile = Join-Path $env:LOCALAPPDATA 'arknights-mcp.token'
Start-Process -Verb RunAs -FilePath $exe -ArgumentList "--http 127.0.0.1:2607 --token-file `"$tokenFile`""
```

- **Streamable HTTP 客户端**（Antigravity / Codex / Claude Code / Cursor）：连接 `http://127.0.0.1:2607/mcp` 并附带令牌文件中的 Bearer Token。
- **仅支持 stdio 的客户端**：使用同一二进制启动 `--proxy http://127.0.0.1:2607/mcp --token-file <令牌文件路径>` 桥接。
- **单机只读试用**：客户端也可直接以 `stdio` 模式启动 `arknights-mcp.exe --read-only`。

完整客户端配置模板、工具参数、关外导航、浮窗验收与前台采样命令见 [MCP 使用指南](docs/MCP_USAGE.md)；推荐的低 Token 查情报与战斗执行流程见 [智能体操作手册](docs/AGENT_PLAYBOOK.md)，实测指标与评估见 [情报评估报告](docs/INTEL_EVAL_REPORT.md)。

---

## Workspace 结构

| crate | 职责 |
| --- | --- |
| `arknights-frame-ops` | 将战斗动作规划为键鼠、触控与等待步骤，纯跨平台、支持离线检查 |
| `arknights-frame-win32` | 发现游戏窗口，读取帧率、UI 缩放与键位，在前台客户区执行物理扫描码与触控输入 |
| `arknights-observe` | WGC 截屏、`fp24` 帧时钟、单文件 MIT 地图包 / 筛选情报包 / MAA 目录加载、3D 投影与网格 PNG |
| `arknights-plan` | 解析与静态校验 `frame_exact` 配置（兼容 MAA Copilot 扩展字段），从 Trace 提炼计划 |
| `arknights-runtime` | 管理会话修订号、场上账本、确认屏障、1 倍速锁帧、关外导航、重开与复刻报告 |
| `arknights-mcp` | 暴露 28 个工具与 4 个资源，提供 stdio / 回环 HTTP / proxy、Win32 HUD、审计、玩家编队档案与 `pack-data`/`sync-data`、`pack-intel`/`sync-intel` |

---

## Win32 跟随浮窗（HUD）

Windows 下 `--http` 服务默认开启左上角浮窗（`--no-hud` 可关闭；`stdio` 模式通过 `--hud` 按需开启；`--proxy` 由对应 HTTP 服务统一管理）：

- 未调用 `session_attach` 前自动探测可见游戏窗口并显示 `waiting attach`；
- 附着后跟随目标游戏窗口客户区左上角与 DPI，顶栏显示模式、关卡、修订号与逻辑帧，下方保留最近 8 次调用（执行中 `▶` 原地刷新为 `✓` / `◌` / `✗` / `!`）；
- 切到其他应用时浮窗贴附在游戏窗口 Z-order 之上，可被覆盖游戏的其他窗口自然遮挡；游戏最小化、隐藏或关闭时自动隐藏。

---

## 从关外菜单选关并进关

1. 在大厅或选关界面调用 `session_attach({})`。
2. 调用 `observe_screen({"overlay": "ui_grid"})` 读取按钮归一化 `[0..1, 0..1]` 坐标（传 `save_path` 可落盘保存 PNG，传 `include_image: false` 可省略图像块）。
3. 通过 `ui_click` 导航至编队界面，调用 `session_set_stage` 加载目标关卡，再用 `stage_enter` 进关（自动复位时钟并暂停在 `1x_paused`）。
4. 录制战斗动作，调用 `trace_export_plan` 导出 `frame_exact` 计划，并在新局执行 `plan_replay` 复刻。

---

## 诊断示例与 CLI 工具

```powershell
# 离线预览部署手势步骤
cargo run --example deploy_dry_run

# 检查国服注册表键位、UI 缩放与可见游戏窗口（Windows）
cargo run -p arknights-frame-win32 --example inspect_client

# 只读采样指定游戏 PID 并导出带地图网格与槽位标注的 PNG
cargo run -p arknights-observe --example observe_probe -- (Get-Process Arknights | Select-Object -First 1).Id --stage main_01-07 --slots 8 --max-width 1280 --png observation.png

# 离线/实机预览或执行 frame_exact 计划复刻（实机去掉 --dry-run）
cargo run -p arknights-runtime --example replay_plan -- --plan plan.json --region cn --slots 8 --bind-slot "0=桃金娘" --dry-run --report preview.json

# 检查帧率与本机等待器抖动（Windows）
cargo run -p arknights-frame-win32 --example frame_rate -- (Get-Process Arknights | Select-Object -First 1).Id cn
cargo test --release -p arknights-frame-win32 measure_wait_jitter -- --ignored --nocapture
```

---

## 作为 Rust 库调用

在调用方的 `Cargo.toml` 中将 `arknights-frame-ops` 与 `arknights-frame-win32` 加为路径依赖，目标点使用当前游戏客户区的物理像素（左上角为原点）：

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

| 作战意图 | Rust 接口 |
| --- | --- |
| 按下时或松开时切换暂停 | `PressPause`、`ReleasePause`，按触发方式任选其一 |
| 切换倍速 | `ToggleSpeed` |
| 过帧后回到暂停 | `Advance(Ms16 / Ms33 / Ms166 / Custom(duration))` |
| 对已选干员开技能或撤退 | `Selected(Skill / Retreat)` |
| 作战中点击干员并操作 | `OneClick(point, Skill / Retreat)` |
| 暂停中选中干员、释放技能、撤退或切换视角 | `PauseSelect(point)`、`Paused(point, Skill / Retreat)`、`SwitchView(point)` |
| 部署干员与关外点击 | `Deploy(DeployParams)`、`UiClick(point)` |

---

## 构建与测试

- `arknights-mcp` 默认启用 `mimalloc` 全局分配器（仅声明在二进制入口，不污染库 crate）；如需切回系统分配器，构建时加 `--no-default-features`。
- 本地运行全量校验：

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
python .github/hygiene.py
```

---

## 许可证

本项目采用 [MIT License](LICENSE)。WGC / `fp24` 适配自 MIT 协议的 `ArknightsCostBarRuler`，独立地图包来源于 MIT 协议的 `yuanyan3060/Arknights-Tile-Pos`，全局分配器使用 MIT 协议的 Microsoft `mimalloc`。详细版权与依赖声明见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。
