# 通过 MCP 操作与复刻关卡

从 workspace 根目录构建服务。客户端的 `command` 填写生成的二进制绝对路径。Windows 下的产物为 `target/release/arknights-mcp.exe`。

```powershell
cargo build --release -p arknights-mcp
```

## 地图包与同步

`sync-data` 从项目的滚动 Release 获取清单，调用系统 `curl` 下载同目录的地图包，核对 SHA-256、清单和全部关卡后安装。命令摘要在 stderr。将示例的仓库占位符换为实际发布仓库。

```powershell
arknights-mcp sync-data --manifest-url 'https://github.com/<OWNER>/<REPO>/releases/download/stage-data/manifest.json'
```

也可以设置 `ARKNIGHTS_DATA_MANIFEST_URL` 后直接运行 `arknights-mcp sync-data`。命令行 URL 优先。指定 `--mirror PREFIX` 时，请求地址为 `PREFIX/<完整清单 URL>`；单独使用镜像目录且未配置清单 URL 时，请求 `PREFIX/manifest.json`。系统代理与 TLS 由 curl 处理。本地清单与缓存文件哈希一致时跳过包下载，`--force` 强制重新下载。

从 MIT 上游检出目录创建包，或在离线机器上安装已下载的包：

```powershell
arknights-mcp pack-data --input ./Arknights-Tile-Pos --output stage-pack.json.gz --manifest manifest.json --source yuanyan3060/Arknights-Tile-Pos
arknights-mcp sync-data --from-file stage-pack.json.gz --sha256 <SHA256>
```

将 `<SHA256>` 换为可信清单的摘要。离线模式可省略该参数。打包输入支持上游的 `levels.json` 数组、含 `overview.json` 的拆分目录，或其 MAA `resource/` 父目录。输出扩展名 `.gz` 启用 gzip，`.json` 输出明文。包内 `generated_at` 为十进制 Unix 秒，取 `SOURCE_DATE_EPOCH`，默认 `0`，相同输入与时间戳可重现同一摘要。每周同步工作流从上游打包，数据 Release 同时提供上游的 MIT 许可和版权声明。[地图数据来源](https://github.com/yuanyan3060/Arknights-Tile-Pos)

MCP 优先使用调用时传入的 `data_dir`，其次是 `--data-dir`、`ARKNIGHTS_DATA_DIR`、默认缓存。可指定包文件、含 `stage-pack.json.gz` 或 `stage-pack.json` 的目录、MAA 的 `resource/` 或直接的地图目录。独立包提供地图；需要干员目录的调用可读取 MAA 的 `resource/battle_data.json`。

默认缓存是 Windows 的 `%LOCALAPPDATA%/arknights-agent-suite/data` 或 Unix 的 `$XDG_DATA_HOME/arknights-agent-suite/data`。Unix 未设置 XDG 变量时使用 `$HOME/.local/share/arknights-agent-suite/data`。用 `sync-data --output DIR` 安装到其他目录时，可用 `--data-dir DIR` 启动服务。

### 情报包与同步（`pack-intel` / `sync-intel`）

`intel_stage`、`intel_coverage`、`intel_operator`、`intel_enemy`、`intel_search` 和 `arknights://stage/intel` 既支持直接读取本地 `ArknightsGameData` 目录，也支持通过 `sync-intel` 同步筛选压缩后的 `intel-pack.json.gz`：

```powershell
arknights-mcp sync-intel --manifest-url 'https://github.com/<OWNER>/<REPO>/releases/download/intel-data/manifest.json'
```

也可以设置 `ARKNIGHTS_INTEL_MANIFEST_URL`，或从本地 `ArknightsGameData` 检出目录按前缀筛选打包并离线安装：

```powershell
arknights-mcp pack-intel --input ./ArknightsGameData --output intel-pack.json.gz --manifest manifest.json --stage-prefixes main_,act,camp_,wk_,pro_,sub_,guide_,tr_,hard_,tough_
arknights-mcp sync-intel --from-file intel-pack.json.gz --sha256 <SHA256>
```

`pack-intel` 自动过滤掉召唤物/陷阱、`isNotObtainable` 干员（可用 `--include-unobtainable` 保留）、未被引用的技能与攻击范围、纯剧情关及缺失地图文件，并裁剪关卡瓦片大矩阵与未定义敌人字段。默认安装缓存为 Windows 的 `%LOCALAPPDATA%/arknights-agent-suite/intel` 或 Unix 的 `$XDG_DATA_HOME/arknights-agent-suite/intel`，服务启动时自动发现。每周同步工作流（`.github/workflows/intel-data.yml`）会自动稀疏拉取上游并更新 `intel-data` 滚动 Release。

先用 `intel_stage({"stage_id":"camp_01","detail":"summary"})` 查看每波的名义时间、出兵数、敌人 ID 和路线索引。摘要里的敌方属性数组按同一响应的 `enemy_stat_fields` 顺序排列。省略的 `mechanic_tags` 表示未识别到标签。用 `include_terrain:true` 读取地图坐标组。`ground_passable_only` 表示可通行但无法部署的格子，可能与出入口重合。旧版数据包缺少地形时，可更新数据包或指定完整游戏数据目录。

`intel_coverage({"stage_id":"1-7","operator":"Kroos"})` 默认返回前五个合法部署方案，`top_k` 最大为 15。传入 `tile:[1,2]` 与 `direction:"Right"`（仅接受 `Up`/`Down`/`Left`/`Right`）可检查指定位置的越界情况、地形、非隐藏预设占用（隐藏预设以 `has_hidden_predefine_overlap` 单独标出）和覆盖路线。传入 `skill_index:1` 可使用对应已解锁技能范围（按当前 `elite`/`level` 校验解锁条件），技能没有独立范围时沿用基础范围。路线命中统计明确的起点、移动途经点、`appear_at_pos` 出现点和终点。查询单条路线时使用 `route_index`，并可用 `include_waves:false`、`include_enemies:false` 省去无关内容。[智能体操作手册](AGENT_PLAYBOOK.md)

查询剿灭等长关卡时，可向 `intel_stage` 传入 `{"stage_id":"camp_01","wave_index":0,"include_routes":false}`。波次从 0 开始，敌人总数按必出 `count` 与随机条件分支 `conditional_count` 分别统计。时间以开战为起点，按脚本延迟和重复间隔估算。清场条件、随机分支和实际移动会影响抵达时间。`waves[].actions` 包含装置激活等非出兵事件，可用事件的 `key` 与预设装置的 `alias` 对照。

## 客户端配置

**Claude Code** 在项目根目录的 `.mcp.json` 中添加以下配置。**Cursor** 在项目的 `.cursor/mcp.json` 中使用同一段配置。将二进制加入 PATH，或把 `command` 换为程序绝对路径。使用 MAA 时将 `<MAA_RESOURCE_DIR>` 换为资源目录，使用默认地图缓存时可省略整个 `env` 条目。连接后用 `tools/list` 检查 28 个工具。[Claude Code MCP 配置](https://code.claude.com/docs/en/mcp) · [Cursor MCP 配置](https://cursor.com/docs/context/mcp)

```json
{
  "mcpServers": {
    "arknights": {
      "type": "stdio",
      "command": "arknights-mcp",
      "args": ["--read-only"],
      "env": { "ARKNIGHTS_DATA_DIR": "<MAA_RESOURCE_DIR>" }
    }
  }
}
```

**Antigravity** 在 `mcp_config.json` 的 `mcpServers.arknights` 下复用上例的 `command`、`args` 和 `env` 三项。IDE 可通过 Manage MCP Servers → View raw config 打开配置。[Antigravity MCP 配置](https://antigravity.google/docs/ide/mcp)

**Codex** 在 `~/.codex/config.toml` 中添加以下条目。示例以全局干跑模式启动，可检查输入规划和复刻报告。[Codex MCP 配置](https://developers.openai.com/codex/mcp/)

```toml
[mcp_servers.arknights]
command = "arknights-mcp"
args = ["--dry-run"]
tool_timeout_sec = 120

[mcp_servers.arknights.env]
ARKNIGHTS_DATA_DIR = "<MAA_RESOURCE_DIR>"
```

**通用 stdio 客户端** 启动同一可执行文件，分别连接 stdin、stdout 和 stderr。以 UTF-8 逐行发送 JSON，按请求 ID 匹配响应。支持 `2024-11-05` 与 `2025-03-26`。下面的三条请求和一条通知会产生三行响应。通知无需等待回执。[MCP stdio 传输规范](https://modelcontextprotocol.io/specification/2025-03-26/basic/transports)

```jsonl
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"battle-agent","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"plan_validate","arguments":{"plan_json":{"stage_name":"main_01-07","actions":[{"type":"Output","frame":0}]}}}}
```

## 独立高权限常驻服务（一次 UAC，多客户端复用）

在游戏所在的 Windows 交互桌面，从仓库根目录运行以下 PowerShell 命令。替换 MAA 资源目录。用同一 Windows 账户提权，令牌写入当前用户的本地应用数据目录。各客户端共享游戏会话、修订号和急停信号。

```powershell
$exe = (Resolve-Path '.\target\release\arknights-mcp.exe').Path
$tokenFile = Join-Path $env:LOCALAPPDATA 'arknights-mcp.token'
$maa = '<MAA_RESOURCE_DIR>'
Start-Process -Verb RunAs -FilePath $exe -ArgumentList "--http 127.0.0.1:2607 --data-dir `"$maa`" --token-file `"$tokenFile`""
```

服务显示监听地址后，在普通权限 PowerShell 中运行以下命令，再从此终端启动需要环境变量的客户端。健康检查返回 `ok: true`，连接后的 `tools/list` 返回 28 个工具。

```powershell
Invoke-RestMethod http://127.0.0.1:2607/health
$env:ARKNIGHTS_MCP_TOKEN = (Get-Content -Raw -LiteralPath $tokenFile).Trim()
```

服务也支持 `127.0.0.1:0`（系统分配端口）和 `[::1]:2607`。HTTP 模式依次选用 `--auth-token`、`--auth-token-env` 或系统随机源生成的 256 位令牌。指定 `--token-file` 时，stderr 显示 URL 与文件位置。省略该选项时，stderr 显示 URL 与令牌。保护令牌文件及其父目录，持有凭据的程序可使用服务的输入及文件权限。服务重启并生成新令牌后重新读取令牌文件。全局 `--read-only`、`--dry-run` 和 `--audit-log` 均配置在常驻进程上。

**Antigravity** 在用户的 `mcp_config.json` 中填入令牌文件的实际值。[Antigravity 配置](https://antigravity.google/docs/mcp/?tab=ide)

```json
{"mcpServers":{"arknights":{
  "serverUrl":"http://127.0.0.1:2607/mcp",
  "headers":{"Authorization":"Bearer <TOKEN>"}
}}}
```

**Codex** 在 `~/.codex/config.toml` 中引用启动环境中的令牌。[Codex 配置](https://developers.openai.com/codex/mcp/)

```toml
[mcp_servers.arknights]
url = "http://127.0.0.1:2607/mcp"
bearer_token_env_var = "ARKNIGHTS_MCP_TOKEN"
tool_timeout_sec = 120
```

**Claude Code** 使用项目的 `.mcp.json`。[Claude Code 配置](https://code.claude.com/docs/en/mcp)

```json
{"mcpServers":{"arknights":{
  "type":"http","url":"http://127.0.0.1:2607/mcp",
  "headers":{"Authorization":"Bearer ${ARKNIGHTS_MCP_TOKEN}"}
}}}
```

**Cursor** 使用 `.cursor/mcp.json`。[Cursor 配置](https://cursor.com/docs/context/mcp)

```json
{"mcpServers":{"arknights":{
  "url":"http://127.0.0.1:2607/mcp",
  "headers":{"Authorization":"Bearer ${env:ARKNIGHTS_MCP_TOKEN}"}
}}}
```

**stdio 桥接** 适用于只支持 stdio 的客户端。将 `<TOKEN_FILE>` 换为上文 `$tokenFile` 的实际路径。普通请求逐条转发，`session_abort` 使用独立连接，在长请求等待确认期间也可用。客户端按 JSON-RPC ID 匹配返回结果。

```json
{"mcpServers":{"arknights":{
  "command":"arknights-mcp",
  "args":["--proxy","http://127.0.0.1:2607/mcp","--token-file","<TOKEN_FILE>"]
}}}
```

代理依次从 `--auth-token`、`--auth-token-env`、`--token-file` 和 `ARKNIGHTS_MCP_TOKEN` 读取凭据。HTTP 的 `POST /mcp`、`DELETE /mcp` 均需 Bearer 鉴权。通知返回空体 202。所有端点都校验回环 Host 并拒绝带 Origin 的请求。结束客户端连接后，游戏会话继续驻留。在服务控制台按 Ctrl+C 结束进程。

## 从关外菜单选关并进关

1. 在大厅或选关界面调用 `session_attach({})`。返回 `stage_id: null` 与初始 `state_rev`。多窗口时可传 `pid`。已知关卡时仍可直接传入 `stage_id`。
2. 调用 `observe_screen({"overlay":"ui_grid"})`。以左上角为原点，读出导航按钮的水平、垂直比例。无地图时默认显示此网格，加载地图后默认显示逻辑地图格。保存同一份 PNG 可用 `observe_screen({"save_path":"captures/menu.png","include_image":false})`。父目录需要存在，路径在服务所在机器上解析。成功后文本块含 `saved_path`。默认返回图像块，关闭后只返回文本。`--read-only` 拒绝保存，`--dry-run` 返回 `saved: false`。
3. 确认目标后调用 `ui_click({"point":[0.55,0.68],"expected_rev":7})`，比例与修订号均为示例。重复观察与点击直至编队界面。每步使用最近一次观察或动作返回的修订号。默认等待 200 ms 的新采样。使用物理客户区像素时传 `coords:"pixels"`。战斗内常规操作使用 `battle_*`，确需直接点击时显式传 `allow_in_battle:true`。
4. 调用 `session_set_stage({"stage_id":"main_01-07"})`，核对宽高并保存新修订号。该调用可在只读会话中加载元数据，`data_dir` 可覆盖资源目录。用 `stage_map_info({})` 检查地图。
5. 在编队画面调用 `stage_enter({"expected_rev":9,"dry_run":true})` 核对目标像素。默认开始点为 `[0.822,0.681]`，需要时用 `start_button` 替换。确认后用最新修订号执行真实调用。服务在点击前复位时钟，等待进入活跃战斗，默认暂停并切回 `1x_paused`。用 `observe_state({})` 检查实际确认帧。传 `pause_on_start:false` 可保留进入时的速度与运行态，总超时默认 30000 ms。
6. 用战斗工具录制，导出 Trace 并校验计划。下一局在相同起始条件下执行 `plan_replay`，核对每个动作的确认帧。新局会清空场上部署表和旧 Trace 条目，导出应在下一次进关或重开前完成。

## 模式和数据

| 参数 | 行为 |
| --- | --- |
| `--data-dir DIR` | 指定地图包、含包目录、MAA 资源目录或含 overview.json 的地图目录。工具参数优先，其次是 CLI、环境变量和默认缓存。 |
| `--gamedata-dir DIR` | 指定 `ArknightsGameData` 根目录或 `gamedata/` 目录，供 `intel_stage`、`intel_coverage`、`intel_operator`、`intel_enemy`、`intel_search` 与 `arknights://stage/intel` 按需查询完整关卡波次、路线、干员与敌人情报（默认读取 `ARKNIGHTS_GAMEDATA_DIR` 或回退到 `--data-dir` / 缓存目录）。 |
| `--profile FILE` | 指定玩家干员练度与预设编队档案路径（默认读取 `ARKNIGHTS_PROFILE` 或用户配置目录 `profile.json`），供 `squad_profile_get`、`squad_profile_update`、`squad_bind_batch` 以及 `intel_operator`/`intel_coverage`（`use_profile: true`）使用。 |
| `--read-only` | 允许附着、观察、地图、校验、内存导出和干跑复刻。拒绝绑定、战斗控制、重开、写盘导出和真实复刻。单次附着的 `read_only: true` 可进一步收紧权限。急停始终可用。 |
| `--dry-run` | 强制写操作预览，返回 `planned_steps` 或逐动作 `Planned` 报告。干跑绑定只检查槽号和修订号。导出仅返回 JSON，复刻失败图也不落盘。两种模式同时开启时，写工具仍受只读限制。 |
| `--audit-log FILE` | 以 JSONL 追加每次工具调用的时间戳、工具名、参数摘要、耗时、成功标志、错误码，以及可用的修订号与确认帧。父目录须存在。 |
| `--hud` / `--no-hud` | 控制 Windows 游戏左上角浮窗。HTTP 服务默认开启，stdio 默认关闭。两个开关互斥，`--proxy` 拒绝这两个选项。Linux 接受服务端开关并使用空实现。 |
| `--help` / `--version` | 使用 stderr 显示帮助或版本，也支持 `-h` / `-V`。stdout 专用于协议响应。 |

`plan_validate` 可在未附着时使用。指定 `stage_id` 会加载该地图参与边界检查。Linux 可运行服务、静态检查和离线协议测试。实机附着使用 Windows 的 WGC 和前台输入后端。

## 从暂停观察到复刻验收

### 前台实机内存与句柄采样

启动 MCP 服务后，在另一个 PowerShell 运行以下命令，再切回游戏。每两秒输出各个 MCP 进程的 PID、私有提交量、工作集、峰值工作集、句柄数和线程数。多个实例同时运行时按 PID 对照。按 Ctrl+C 结束采样。

```powershell
while ($true) {
    Get-Process -Name arknights-mcp -ErrorAction SilentlyContinue | ForEach-Object {
        [pscustomobject]@{
            Time       = Get-Date -Format 'HH:mm:ss'
            PID        = $_.Id
            PrivateMiB = [math]::Round($_.PrivateMemorySize64 / 1MB, 2)
            WorkingMiB = [math]::Round($_.WorkingSet64 / 1MB, 2)
            PeakWSMiB  = [math]::Round($_.PeakWorkingSet64 / 1MB, 2)
            Handles    = $_.HandleCount
            Threads    = $_.Threads.Count
        }
    } | Format-Table -AutoSize
    Start-Sleep -Seconds 2
}
```

可在首次附着前、持续截图后、重复附着后和停止请求两分钟后各记录一段。同一窗口尺寸下，对比预热后各轮结束的计数。工作集会随系统裁剪而波动，峰值工作集在进程生命周期内只增不减。

### 战斗操作验收

1. **附着并暂停。** 进入目标关卡后调用 `session_attach({"stage_id":"main_01-07","region":"cn","slot_count":8})`。多窗口时指定 `pid`。中途附着时，用 `current_frame` 提供独立确认过的逻辑帧，默认起点为 0。读取返回的 `state_rev`。在运行画面调用 `battle_set_paused`，传入 `paused: true` 和最新的 `expected_rev`。2 倍速会停在 `2x_paused`，再调用 `battle_toggle_speed` 可切到锁帧操作所需的 `1x_paused`。
2. **读图并选格。** `observe_screen({})` 返回同一次采样的状态文本和带坐标网格的 PNG。默认宽度上限 1280。`overlay: "full"` 增加部署栏标记，`"none"` 返回原图。`stage_map_info` 的 `tiles.ground`、`tiles.high`、`tiles.door_red`、`tiles.door_blue`、`tiles.device` 提供逻辑坐标。部署时可用 `view_mode: "deploy_side"` 核对投影。
3. **执行语义动作。** 以 `squad_bind_slot` 将零基槽号绑定到画面中的干员名，再调用 `battle_deploy`。部署参数示例为 `{"operator_name":"桃金娘","tile":[3,2],"direction":"Right","expected_rev":7}`。格子和修订号仅作示例，应换成当前关卡的观测值。也可按 `slot_index` 部署。`battle_skill` 和 `battle_retreat` 接受干员名或格子，装置技能使用格子。
4. **逐步推进。** 将每次回执中的 `state_rev` 作为下一步的 `expected_rev`。调用 `battle_advance` 时从 `delta_frames` 和 `to_frame` 中选一项。检查返回的 `confirmed_frame` 后再决定下一步。干跑仅预览下一次可确定的输入，后续脉冲取决于实测帧。遇到 `isError: true`，解析第一个文本块的 JSON。`StaleState` 包含 `current_rev` 和 `current_frame`，重新观察并核对目标后再提交。
5. **导出和校验。** 调用 `trace_export_plan({"title":"1-7 试跑","output_path":"plans/1-7.json"})`，读取返回的 `plan`、`valid` 和 `diagnostics`。`plan_validate` 接受 `plan_path` 或 `plan_json`（配置对象或序列化的 JSON 文本）。导出先于重开，以保存本局已确认的动作。
6. **重开和复刻。** 在布局已核对的窗口调用 `stage_restart`。可先传 `dry_run: true` 在 `planned_steps` 中核对三个点击中心。默认等待离开战斗，复位时钟并等待新局出现可信的 `1x_paused`。新局须能进入开局暂停画面。设置 `wait_start_pause: false` 会在确认离场并派发开始点击后返回，跳过时钟复位和开局暂停等待。成功后场上表、槽位绑定和旧 Trace 条目清空，关卡、计划元信息和干员表保留。按名称部署的计划需先重新绑定槽位；按槽号录制的部署保留槽号。
7. **验收。** 在新局相同起始条件下调用 `plan_replay({"plan_path":"plans/1-7.json"})`。真实执行前移除客户端配置中的全局只读或干跑参数并重启服务、重新附着。检查 `outcome: "Completed"`、各动作的 `status: "Confirmed"` 和 `drift_frames: 0`。续跑参数 `start_from_frame` 指定已执行前缀的末帧。仅在明确接受漂移时设置 `allow_frame_drift: true`。真实复刻可指定 `failure_screenshot_dir`；执行失败的结构化错误中，`report` 保留逐动作结果与现场上下文。

可随时读取 `arknights://session/state`、`arknights://session/trace`、`arknights://stage/map` 和 `arknights://stage/intel`，资源 MIME 类型均为 `application/json`。`intel_stage`、`intel_coverage`、`intel_operator`、`intel_enemy`、`intel_search` 均为只读工具，可在未附着或 `--read-only` 模式下直接离线调用。使用 `session_status` 查看时钟可用性、最近状态、录制条目数和急停标记。客户端可在另一条未完成请求期间发送 `session_abort`。服务会立即置位共享急停信号，运行时在输入步骤和等待期间检查该信号。继续控制需要重新附着。

## 浮窗实机验收

1. 在游戏所在的 Windows 交互桌面启动 `arknights-mcp --http 127.0.0.1:2607 --dry-run`。服务约每 500 ms 查找一次可见且未最小化的游戏窗口，优先选择前台窗口，其次选择客户区面积最大的窗口。连接客户端前即可在游戏左上角看到 `[DRY-RUN | http] waiting attach`。没有候选窗口时浮窗隐藏。连接后调用 `session_attach({})`，确认浮窗跟随实际附着窗口，顶栏修订号与回执一致。普通模式显示 `LIVE`，只读模式显示 `READ-ONLY`。
2. 移动游戏窗口、缩放客户区或拖到不同缩放比例的显示器，观察边距、字号和可见行数。游戏在前台时浮窗置顶。切到聊天窗口后，浮窗紧贴游戏上方，聊天窗口可以自然遮住重叠部分；移开聊天窗口即可看到浮窗。整个过程应保持当前应用的焦点。最小化、隐藏或关闭附着窗口时浮窗隐藏，还原同一窗口后恢复显示。
3. 在已连接的 RDP 或远程串流桌面确认可见同一浮窗。用鼠标或触控点击浮窗覆盖的无副作用位置，确认游戏收到输入。可用 `WindowFromPoint` 核对该点所属 PID。浮窗使用默认捕获属性 `WDA_NONE`；项目的 WGC 通过 `CreateForWindow(game_hwnd)` 只采集游戏窗口，独立顶层浮窗不会进入截图或费用尺输入。调用 `observe_screen({"overlay":"none"})`，放大 PNG 左上角核对游戏像素。
4. 调用 `observe_state` 或 `session_status`，核对顶栏的帧号与 `elapsed_frames`、战斗态与 `battle_state`。在已加载地图的暂停战斗中试一次干跑部署，用回执核对 `◌`、确认帧及修订号。连续发出九次工具调用，核对只保留最近八行。
5. 在一次未完成的调用期间从另一连接发送 `session_abort({"reason":"实机验收"})`。确认顶栏立即变红，调用行从 `▶` 就地显示结果与耗时。重新附着后顶栏应恢复。以 `--no-hud` 重启 HTTP 服务可核对关闭行为。stdio 模式以 `--hud` 启动，结束输入流后确认服务和浮窗一同退出。

浮窗只显示最近收到的工具事件。80 ms 定时器用于跟随窗口，帧号来自工具观测或动作回执。繁忙时可丢弃显示事件，需要留存全部调用时使用 `--audit-log`。

## Windows 实机条件

- 在登录用户的交互桌面运行客户端与服务。执行输入时游戏窗口须处于前台且目标位置无遮挡。沙箱、服务桌面或已断开的远程桌面无法替代真实交互桌面。
- 游戏与服务使用一致的管理员权限级别。WGC 帧和输入点以客户区物理像素为准。切换显示器、DPI、分辨率或游戏 UI 缩放后，重新附着并核对网格和槽位。需要时显式传入 `ui_scaler`。
- 输入超时时运行 `cargo run -p arknights-frame-win32 --example inspect_client`，检查目标 PID、前台状态、暂停键和双方的完整性级别。常见 RID 为 8192（中）和 12288（高）。若目标显示 `PermissionDenied`，表示当前进程无法读取其令牌，实际 RID 仍未知。若双方级别相同，继续对照操作前后的暂停图标、费用条和连续采样。Windows 接受按键事件后，仍须由画面确认动作生效。
- 原生输入后端会按游戏窗口线程的键盘布局把绑定键转换为物理扫描码，并在松键和中断清理时复用按下时的编码。国服实机中，Space 的扫描码为 `0x39`。暂停与恢复可以用右上角播放三角和双竖线交叉核验。
- 重开的默认坐标以客户区比例表示，UI 缩放参与换算。不同客户端的弹窗和开始按钮布局可能不同。Rust 调用方可用 `RestartConfig` 覆盖按钮中心、菜单与开始画面的视觉锚点及总超时。等待超时或前台丢失后，先检查画面和 Trace，再决定下一步。
- 国服 1-7 演习（实测 2560×1440，`ui_scaler=0.0`）可给 `stage_restart` 传入 `cn_1_7_practice: true`。该模式核验演习标志，逐屏确认放弃弹窗、失败提示、行动结果、1-7 地图节点、演习入口和编队开始按钮。干跑会列出七次点击。默认等待新局并暂停，返回时可检查部署栏和开局帧。其他布局可在编队界面附着会话后手动开始并暂停。
