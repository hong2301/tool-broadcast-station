# broadcast_station（广播站）

**中控系统**：一台机器当中心服务（hub），其他机器加入，所有人用浏览器打开中心控制台
发指令。每台跑的是**同一份 exe**，用配置选角色。

```
浏览器（电脑 / 手机）
      │  http://<hub-ip>:45790/
      ▼
┌──────────── 中心服务 hub（任意一台都能当）────────────┐
│  控制台 UI（内嵌 HTML）   GET /                        │
│  /api/devices  /api/history  /api/events (SSE)        │
│  /api/actions/invoke  ← 统一指令入口                   │
│  /api/agent/{join,report,poll,result}                 │
└──────────────────────────────────────────────────────┘
              ▲  agent 主动出站长轮询 / 上报（终端不开端口）
   ┌──────────┼───────────┐
agent(sun)  agent(comet)  agent(turtle)
本机 tools.json 里的命令 → 执行 → 回执
```

---

## 快速开始

### ① 选一台当中心（比如 comet）

```bash
broadcast_station --init --role hub --name comet
broadcast_station
```

会打印控制台地址：`http://<本机IP>:45790/`

### ② 其他机器加入（sun / turtle）

```bash
broadcast_station --init --role agent --hub http://192.168.31.238:45790 --name sun
broadcast_station
```

> 走 Tailscale 就把 hub 地址换成 `http://100.78.95.53:45790`。
> **只要能访问到 hub 的 IP:端口就行**（同局域网或 Tailscale 组网都可以）。
> 终端只发出站请求，**不需要在它上面开防火墙端口**。

### ③ 打开控制台

电脑或手机浏览器 → `http://<hub-ip>:45790/`

| 操作 | 说明 |
|---|---|
| **设备列表** | 左侧（手机上是顶部横滑）：名字、在线状态、支持的工具。可勾选目标：**全选 / 清空 / 单台** |
| **音量** | 选目标 → 拖滑块 → 应用。目标设备立刻执行 |
| **亮度** | 选目标 → 拖滑块 → 应用。下面列出目标设备的**屏幕 chip**（名字 + 当前亮度；不受控的虚线置灰）；默认勾选所有可控屏，点 chip 可取消；应用时按设备分别发（全选屏 = `all`，只选部分 = 逐屏 `screen` 序号/设备名）；`刷新屏幕` 重新读 |
| **播放声音** | 输入文字 → ▶ 播放 → 目标电脑用系统语音读出来 |
| **背光控制** | 真正关/开屏幕背光（不走亮度 0/屏幕灯）：`list` 列屏幕及是否已关；`on`/`off` 可按屏幕 id 指定，默认全部。Windows 多屏逐屏禁用/恢复显示输出（失败回退 SetDisplayConfig extend，单屏 SC_MONITORPOWER 兜底）；macOS 用 DisplayServices 亮度 0/恢复上次亮度。卡片按屏幕显示 iOS 风格选择 chip，操作时按钮和状态原地 loading，完成后自动 list 更新 |
| **盒盖睡眠** | 笔记本盒盖时是否睡眠（`power.lid`，打开=不睡眠/关闭=正常睡眠；台式机返回不支持） |
| **应用启动器** | 合并 RustDesk / DeskFlow / WorkBuddy 三个启动器到一张卡片：三行应用，每行显示选中在线终端的名字标签（运行中绿色，未运行/未安装灰色），打开/关闭作用于选中且支持该应用的终端；`rustdesk on` 会先关闭 DeskFlow 并刷新其状态；WorkBuddy 三台均已安装 |
| **设备锁** | 锁/解锁内置或外接键鼠设备（`device.lock`，调本机已部署 windowLock/macLock）；macOS 触控板按屏幕 key `target=0x05ac:0x0281:13:12` 传给 macLock |
| **进度监控** | 任务卡片：有总数显示进度条/百分比/ETA/速率，无总数显示大数字；点击展开日志（折叠卡片日志懒加载）；按创建时间**最新在前**，已完成（done 或 current>=total）统一置底；任何任务超过 24h 没有任何更新（含已完成）自动消失；卡片标题菜单可删除 |
| **黑板** | 全黑记事本（textarea），输入自动保存，多端通过 SSE 同步 |
| **虫洞** | 其他项目的入口：iOS 风格圆角 app 图标网格（图标+名字）；点击 app 后虫洞 body 变为内嵌 iframe 浏览区（页面加载转圈；每次点击会带时间戳重拉该 app 图标，无 icon 时自动尝试站点 `/apple-touch-icon.png`；再次点顶栏「虫洞」tab 返回 app 列表，无浮层按钮；当前打开的 app 记在 `localStorage['bs.whapp']`，刷新/再打开虫洞自动恢复，返回列表时清除）。默认内置「信任名单」（微信控制器 web 应用，Tailscale 入口）；配置走 `/api/wormhole` / `<config>/wormhole.json` |
| **最近操作** | 每条指令的回执聚合：哪台 ✓ / ✗（offline / not_supported / 超时…） |
| **布局** | 顶栏含 固定布局（固定后旋屏保持当前布局，再点恢复）/ 刷新；横竖屏卡片排序独立保存；卡片标题栏长按 1 秒后才允许拖动排序；支持横屏侧栏+双列布局、通用 CSS env 安全区按旋转方向映射 |

**记忆**：hub 会把最后一次操作的值存在 `hub_state.json`（也通过 `/api/state` 给控制台）：
刷新页面 / 换一台浏览器打开，音量滑块回到上次数值、播放文本框回到上次内容、目标选择也恢复；
设备卡片上还会显示这台“上次音量”（每台设备上次成功的 `audio.volume`）。

排版：≥820px 左右分栏（左设备、右操作）；<820px 自动上下堆叠，设备横滑，手机可用。

---

## 设计要点

1. **谁都能当中心**：`config.json` 里 `role: "hub"` 就是中心；其余 `role: "agent"` 填 `hub_url`。
   hub 那台机器**也自动跑一个指向自己的 agent**（`127.0.0.1`），所以自己也出现在设备列表里。
2. **终端只出站**：agent 循环 `join → report(每 8s) → poll 长轮询(10s) → result`，
   本机不开任何监听端口 → 同 LAN / Tailscale 可达即可。
3. **指令统一，执行不统一**：所有指令都是 `{action, params, targets}`；
   怎么执行由**每台自己的 `tools.json`** 决定。
4. **命令两层**：小功能进 `src/commands/` 内置命令库（随 exe 发布，启动自动同步到本机）；
   大工具改本机 `tools.json`（不进项目）。广播站只做
   `校验参数 → 填模板 → 直接 argv 执行（不经 shell）→ 收 {code,msg,result} → 回执`。
   **统一输出结构 `{code, msg, result}`**（result 可为 null），`ok` = `code==0`。
5. **没有输入层**：键鼠手势 / 触发规则都在项目外（外部客户端调 `/api/actions/invoke` 即可）。
6. **零额外依赖**：只用 `serde` + `serde_json`，HTTP 自己写（线程/连接，长轮询 + SSE）。

---

## 配置与文件

配置目录默认 `%USERPROFILE%\.broadcast_station\`（macOS `~/.broadcast_station/`），
可用 `BROADCAST_HOME` 覆盖。

| 文件 | 说明 |
|---|---|
| `config.json` | `name` / `role` / `hub_url` / `listen` / `device_id` |
| `tools.json` | 本机可执行命令白名单（首次运行自动生成音量 / 朗读两条） |
| `tools\*.ps1` | Windows 默认工具脚本（音量、朗读） |
| `hub_state.json`（仅 hub） | 控制台“记忆”：上次调用的参数/目标选择 + 每台设备上次成功的参数 |
| `blackboard.txt`（仅 hub） | 黑板文本 |
| `progress.json`（仅 hub） | 进度监控任务卡 + 最近 120 条日志（重启持久化；超过 24h 无更新自动清理） |
| `wormhole.json`（仅 hub） | 虫洞项目链接列表 `{"links":[{name,url,icon,desc}]}`；缺省时返回内置「信任名单」入口 |
| `backlight_state.json` | 本机显示背光状态：Windows 保存各屏 `mon_id`/原 DEVMODE/开关状态；macOS 保存上次非零亮度 |
| `logs/oplog.jsonl`（仅 hub） | 指令历史持久化 |
| `tools/` | 本机内置命令落地目录（脚本/资源）；agent 预设音频缓存位于 `tools/audio.play/presets`，有缓存不再访问 hub |
| 日志 | 开发版（debug）→ 项目 `logs/`；打包版（release）→ exe 同级 `logs/` |

`config.json` 例子：

```json
// hub 机器
{ "name": "comet", "role": "hub", "hub_url": "", "listen": "0.0.0.0:45790", "device_id": "" }

// 终端机器（device_id 首次 join 后自动写回）
{ "name": "sun", "role": "agent", "hub_url": "http://192.168.31.238:45790",
  "listen": "0.0.0.0:45790", "device_id": "7f9a70e455dc" }
```

---

## tools.json：怎么加一个能力

```json
{
  "test.echo": {
    "desc": "回声测试",
    "params": { "text": { "type": "string", "max_len": 100 } },
    "exec": ["cmd", "/C", "echo", "{text}"],
    "timeout_ms": 5000
  }
}
```

- `params`：声明参数类型约束（`int` 带 `min`/`max`，`string` 带 `max_len`）；
  调用方传了**未声明的参数**会被拒；`exec` 里出现的 `{名字}` 必须已声明。
- `exec`：**argv 数组**，占位符 `{param}` 会被替换；**不经过 shell / 不是字符串拼接**。
- `timeout_ms`：超时直接杀掉子进程，回执 `执行超时`。
- 首次运行自动生成的默认工具（按平台）：
  - Windows：`audio.volume`（PowerShell + COM `IAudioEndpointVolume`）、`audio.speak`（`System.Speech`）
  - macOS：`audio.volume`（`osascript -e "set volume output volume {level}"`）、`audio.speak`（`say {text}`）

> 安全提醒：`exec` 就是本机全部权限。当前版本**没有鉴权**，假定只在可信的局域网 / Tailscale 里用。

---

## 命令行

```bash
broadcast_station --init [--role hub|agent] [--hub URL] [--name 名字] [--port 45790]
                                    # 生成/更新配置 + 默认 tools.json
broadcast_station                   # 按配置启动（hub 同时起控制台 + 本机 agent）
broadcast_station --install         # 写入开机自启（启动时自动读现有配置，不用重新 init）
broadcast_station --uninstall       # 移除开机自启
broadcast_station --join            # 打印别的机器如何加入本机
broadcast_station --devices         # 列出中心里已加入的设备（走 API）
broadcast_station --action audio.volume --params '{"level":40}' --target all --wait 3000
broadcast_station --version / --help
```

CLI 也是 API 客户端：`--devices` / `--action` 直接打 `http://127.0.0.1:端口` 或 `hub_url`。

---

## 构建 / 打包

```bash
cargo build --release
cp target/release/broadcast_station.exe dist/
```

### 调试（debug 构建）

- `cargo build`（debug）后，`GET /` **每次从磁盘读 `src/console.html`** → 改 HTML 刷新浏览器就生效，不用重新编译
  （release 版才用编译时内嵌的 HTML，保证单 exe 部署）
- 本地调试起一个临时 hub，别动生产的 comet：
  `BROADCAST_HOME=<临时目录> ./target/debug/broadcast_station.exe --init --role hub --port 45899`
- 所有响应带 `Cache-Control: no-store`，不会出现“改了代码刷新还是旧页”
- 手机端（按 `docs` 里的 iOS Web 实践）：`apple-mobile-web-app-capable`、`viewport-fit=cover` +
  `env(safe-area-inset-*)`、`100dvh`、`apple-touch-icon` 180×180 不透明；
  图标路由：`/icon-16.png` `/icon-32.png` `/icon-180.png` `/icon.ico` `/favicon.ico` `/apple-touch-icon.png`
- Logo / 图标源文件在 `src/assets/`（`logo.svg` + `icon-16/32/64/180.png` + `favicon.ico` 多尺寸）

Windows 一键部署（停旧进程 → 拷 exe → init → --install → 启动）：

```powershell
# comet（hub）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/deploy.ps1 -Role hub -Name comet -Target "C:/Program Files/broadcast_station"
# sun（agent）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/deploy.ps1 -Role agent -Name sun -Hub http://192.168.31.238:45790
# （已有 config.json 时默认保留不重新 init，要重设加 -Force）
```

## 部署位置（三台机器）

源在 `sun_space/library/chocolate_factory/tool/broadcast_station`；
部署路径按「`<盘>/Program Files/<项目>`」约定，三台各不同：

| 机器 | 部署路径 | 角色 |
|---|---|---|
| **sun**（Windows） | `D:/Program Files/broadcast_station/broadcast_station.exe` | agent |
| **comet**（Windows） | `C:/Program Files/broadcast_station/broadcast_station.exe` | **hub** |
| **turtle**（macOS） | `/Applications/broadcast_station/broadcast_station` | agent |

每台的 `--init` 写入个人目录 `~/.broadcast_station/`（config.json / tools.json / tools/）；
打包版日志在 **exe 同级** `logs/broadcast_station.log`。

```bash
# comet
broadcast_station --init --role hub --name comet
# sun / turtle
broadcast_station --init --role agent --hub http://192.168.31.238:45790 --name sun
```

**hub 那台必须放行入站 TCP 45790**（Windows 防火墙规则）——agent 要能连到它，
否则 agent 日志会出现 `join 失败: connection timed out`。

> 排查提醒：本机若设了 `HTTP_PROXY`（代理），`curl http://<hub>:45790/...` 会走代理、
> 结果不可信；测连通性用 `curl --noproxy '*'` 或 `Test-NetConnection <hub> -Port 45790`。

## 目录

```
broadcast_station/
├── src/                       源码
│   ├── main.rs                入口 / CLI
│   ├── config.rs              配置 + 路径（个人目录 / exe 同级日志）
│   ├── util.rs                时间 / 日志 / gen_id
│   ├── http.rs                极简 HTTP 服务端 + 客户端（含 SSE、长轮询）
│   ├── hub.rs                 中心服务：设备注册、指令下发、回执聚合、SSE
│   ├── console.html           控制台 UI（内嵌，响应式）
│   ├── agent.rs               终端：join / report / 长轮询 / 执行 / 回执
│   ├── tools.rs               参数校验 + argv 执行 + 统一 {code,msg,result} + 内置命令同步
│   ├── autostart.rs           --install 开机自启（Windows 计划任务最高权限 / macOS LaunchAgent）
│   ├── assets/                logo.svg + icon-16/32/64/180.png + favicon.ico + wormhole/trust-180.png（内嵌）
│   └── commands/              ★ 内置命令库（一条命令一个目录，随 exe 嵌入）
│       ├── README.md              固定格式/输出结构/跨平台约定 + 怎么加命令
│       ├── audio.volume/          audio.speak/ · audio.play/（含 presets 音频）· audio.presets/
│       ├── display.brightness/    display.screens/ · display.lamp/ · display.backlight/
│       └── power.lid/ · rustdesk/ · deskflow/ · workbuddy/ · device.lock/
├── build.rs                   把 src/commands/ 嵌进 exe
├── docs/                      设计文档与 API 说明
├── data/                      示例配置（config.example.json）
├── scripts/                   部署脚本（deploy.ps1）
├── legacy/v0.1/               旧版（UDP 事件总线 + lock），已不参与编译
└── dist/                      打包产物
```

`legacy/` 是旧 v0.1 留下的，可删。

## 内置命令库（`src/commands/`）

小功能由**广播站自己维护**，放 `src/commands/<action>/`（一条命令一个目录）：

```
src/commands/audio.volume/
├── command.json                desc / params（统一）/ exec（按平台）/ timeout_ms
└── windows/set_volume.ps1      该命令的脚本（用 {CMD_DIR} 引用）
```

- 编译时 `build.rs` 把 `src/commands/` **整个嵌进 exe** → 部署只拷 exe
- 启动时 `sync_builtin()` 把它们写进本机 `~/.broadcast_station/tools.json` +
  `~/.broadcast_station/tools/<action>/` → 终端开箱即用
- 内置命令**覆盖同名条目**；本机自己加的其它 action 保留（大功能/第三方工具走这条，
  只改那台的 `tools.json`，不进项目）
- **参数统一**（`params` 声明一次、站内校验）· **输出统一** `{code,msg,result}`
  （0 成功 / >0 命令自己的 / <0 站错误码 -1..-6，`result` 可为 null）· **跨平台优先**
  （能三端通用就写数组，必须分端写按平台对象 + `<平台>/` 子目录；做不了的平台省略 → `-4`）
- 当前内置（13 个）：`audio.volume`（音量）、`audio.speak`（朗读）、`audio.play`（预设音频）、`audio.presets`（列预设音频）、
  `display.brightness`（亮度 0-100，可按屏幕）、`display.screens`（列屏）、`display.lamp`（屏幕当灯，调外部 screen-lamp）、
  `display.backlight`（背光控制：`op=list|on|off` + 可选 `screen` 屏幕稳定 id；Windows 逐屏禁用/恢复显示输出/单屏系统屏保兜底，macOS DisplayServices 亮度 0/恢复）、
  `power.lid`（盒盖睡眠：`op=status/on/off`）、`rustdesk` / `deskflow` / `workbuddy`（启动器：`status/on/off`，控制台合并为应用启动器卡片）、
  `device.lock`（设备锁，调外部 windowLock / macLock；mac 触控板 target 用真实 group key `0x05ac:0x0281:13:12`，先本地直接执行 macLock 失败才回退 Terminal；状态/列表只读直连）
- 预设音频资源中心化：`audio.play/presets` 的 wav 资源由 hub 提供（`GET /api/presets`、`/api/presets/file?name=...`）；终端启动/执行 audio 命令前只在**本地没有缓存**时向 hub 拉取到 `tools/audio.play/presets/`，有缓存不发请求。
- 完整格式与加新命令步骤见 [`src/commands/README.md`](src/commands/README.md)

## 尚未做

- 托盘图标 / 一键打开控制台（现在直接浏览器访问 URL）
- 鉴权 / 邀请码（当前无鉴权）
- 进程管理、待办事项等模块
- 虫洞链接的图形化编辑界面（目前用 `POST /api/wormhole` 或编辑 `wormhole.json`）
