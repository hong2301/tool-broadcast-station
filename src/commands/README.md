# 命令库（src/commands/）

广播站的**内置命令**放这里：**一条命令 = 一个目录**，随 exe 一起发布，
启动时自动部署到每台终端（写进那台的 `~/.broadcast_station/tools.json` 和
`~/.broadcast_station/tools/<action>/`），终端**开箱即用**。

> 大功能 / 第三方工具**不放这里**：由各自在本机维护，直接改本机
> `~/.broadcast_station/tools.json`（同一套格式）。内置命令和本机命令共用一个名字空间，
> `tools.json` 里除了内置的之外都保留不动。

## 现有命令

| action | 说明 | 参数 | windows | macos | linux |
|---|---|---|---|---|---|
| `audio.volume` | 设置系统音量（0-100） | `level` int 0..100 | `powershell -File windows/set_volume.ps1`（COM `IAudioEndpointVolume`） | `osascript -e "set volume output volume {level}"` | `amixer -q sset Master {level}%` |
| `audio.play` | 播放预设音频（读 `presets/` 按文件名排序的第 N 个；`name` 去掉开头序号前缀和扩展名） | `preset` int 1..9 | PS：`windows/play.ps1` WPF MediaPlayer；`presets/` 音频资源由 hub 提供（`/api/presets`、`/api/presets/file`），各终端本地缓存 `tools/audio.play/presets`：已有缓存不再请求 hub，没有缓存才向 hub 拉取 | `macos/play.sh` → `afplay` | `linux/play.sh` → `paplay/aplay/mpv` |
| `audio.presets` | 列出预设音频（只读：`{presets:[{index,file,name}]}`，读 `../../audio.play/presets` 按文件名排序） | 无 | `windows/list_presets.ps1` | `macos/list.sh` | `linux/list.sh` |
| `audio.speak` | 用系统语音朗读一段文字 | `text` string ≤1000 | `powershell -File windows/speak.ps1`（`System.Speech`） | `say {text}` | `spd-say {text}` |
| `display.brightness` | 设置屏幕亮度（0-100，可按屏幕） | `level` int 0..100；`screen` string 可选（默认 `all`） | `powershell -File windows/set_brightness.ps1`：DDC/CI（VCP 0x10）逐台设→回读校验；全部不响应时回退 WMI（笔记本内置屏） | `sh windows/…/brightness.sh` → 有 `brightness` CLI 就用它，否则跑内置 `brightness.swift`（调用私有框架 `DisplayServices`） | `sh linux/brightness.sh`（`brightnessctl`，`screen` 当设备名） |
| `display.backlight` | 背光控制（真正关/开背光）：`list` 列屏幕+当前是否关闭；`on`/`off` 打开/关闭背光（不传 `screen`=全部屏可选） | `op` string 可选默认 `list`（`list`/`on`/`off`）；`screen` string 可选默认 `all`（稳定屏幕 id，如 `XMI23C3` / `HKC2716` / `builtin-1`，也兼容序号/名字） | `backlight.ps1`：`list` 不查 DDC，状态按稳定 `mon_id`（`DISPLAY#<hw>#<UID>`）绑定；多屏用 `ChangeDisplaySettingsEx` 逐屏禁用/恢复原 DEVMODE（失败回退 `SetDisplayConfig extend`），单屏无 DDC 用 `SC_MONITORPOWER` 兜底；`DisplayOn` 用 `SetThreadExecutionState`+鼠标微动避免亮→灭→亮；状态存 `<config>/backlight_state.json` | `backlight.sh` → `backlight.swift`（DisplayServices）：`off` 保存当前亮度并设 0（内置屏背光关），`on` 恢复上次亮度（默认 60），`list` 返回 `builtin-<displayID>` | 省略（返回 `-4 not_supported`） |
| `power.lid` | 盒盖睡眠（仅笔记本；台式机返回 `code:4` 不支持） | `op` string 可选默认 `status`（`status` 查询 / `on` 打开=盒盖不睡眠 / `off` 关闭=盒盖正常睡眠） | `lid.ps1`：`powercfg /query` 解析 `SUB_BUTTONS`/`LIDACTION` AC/DC（无此设置=非笔记本）；`on` 设 0（不睡眠）、`off` 设 1（睡眠），`/setactive` 后回读校验 | `lid.sh`：`sysctl hw.model` 需 `MacBook*`；`pmset -g` 读 `SleepDisabled`（1=盒盖不睡眠/打开，0=盒盖正常睡眠/关闭）；`on` 设 1、`off` 设 0，非 root 通过 `sudo -n /usr/bin/pmset`（需给 turtle 配 `/etc/sudoers.d/broadcast-pmset`：`hong ALL=(root) NOPASSWD: /usr/bin/pmset`） | 省略（返回 `-4 not_supported`） |
| `rustdesk` | RustDesk启动器（已安装时可用；未安装 status 返回 `code:4` + `msg`；`on` 内置先关闭 DeskFlow） | `op` string 可选默认 `status`（`status` 查询 / `on` 启动并关闭 DeskFlow / `off` 关闭） | `rustdesk.ps1`：找 `C:\Program Files\RustDesk\rustdesk.exe`（及 x86/LOCALAPPDATA/卸载表）；`status` 看进程与 `RustDesk` 服务；`on` 先停 Deskflow 服务/进程，有 RustDesk 服务则启动服务 + 拉起 `--tray`，无服务则启动 GUI；`off` 停服务并结束 `rustdesk`/`RuntimeBroker_rustdesk` 进程 | `rustdesk.sh`：`/Applications/RustDesk.app`（或 `~/Applications`）；`status` 看 App 内 `Contents/MacOS/` 进程（`RustDesk`/`service`）；`on` 先退出 Deskflow.app（含 core，TERM→KILL），再 `open` 启动 RustDesk；`off` 先 `osascript quit` 再按 App 路径 kill | 省略（返回 `-4 not_supported`） |
| `deskflow` | DeskFlow启动器（已安装时可用；未安装 status 返回 `code:4` + `msg`） | `op` string 可选默认 `status`（`status` 查询 / `on` 启动 / `off` 关闭） | `deskflow.ps1`：找 `C:\Program Files\Deskflow\deskflow.exe`（及 x86/LOCALAPPDATA/卸载表）；`status` 看 `deskflow`/`deskflow-core` 与 `Deskflow` 服务；`on` 启动 `Deskflow` 服务 + 拉起 GUI（自身启动 core）；`off` 停服务并结束 `deskflow`/`deskflow-core`/`deskflow-daemon` | `deskflow.sh`：`/Applications/Deskflow.app`（或 `DeskFlow.app`/`~/Applications`）；`status` 看包内 `Contents/MacOS/` 进程；`on` 用 `open` 启动；`off` 先 `osascript quit` 再按 App 路径 TERM→KILL | 省略（返回 `-4 not_supported`） |
| `workbuddy` | WorkBuddy启动器（三台均安装；status/on/off） | `op` string 可选默认 `status`（`status` 查询 / `on` 启动 / `off` 关闭） | `workbuddy.ps1`：找 `%LOCALAPPDATA%\Programs\WorkBuddy\WorkBuddy.exe`（及 ProgramFiles/卸载表/versions 下 WorkBuddy-app.exe）；`status` 看 `WorkBuddy-app`/`WorkBuddy` 进程；`on` 启动 exe 并轮询进程；`off` 结束 `WorkBuddy-app`/`WorkBuddy` | `workbuddy.sh`：找 `/Applications/WorkBuddy*.app`（或 `~/Applications`）；`status` 看 `Contents/MacOS/` 进程；`on` `open`；`off` `osascript quit` + 按 App 路径 TERM→KILL | 省略（返回 `-4 not_supported`） |
| 亮度 `screen` 参数 | — | `all`（默认）/ 序号 `0`,`1`… / 显示名 `DISPLAY2`、`\\.\DISPLAY2` / 友好名 `Redmi Monitor`、`S2716` / 硬件码 `XMI23C3` | ✔ | 序号 / displayID（`CGDirectDisplayID`） | 设备名 |
| `display.screens` | 列出屏幕（只读查询：序号/设备名/名称/是否可控/当前亮度） | 无 | `list_screens.ps1`：DDC/CI 枚举 + WmiMonitorID 友好名；DDC 全不响应但有 WmiMonitorBrightness（内置屏）时标 `via:"wmi"` | `screens.sh` → `brightness.swift list` | `screens.sh`：扫描 `/sys/class/backlight` |
| `display.lamp` | 屏幕当灯（调用本机已部署的外部工具 **screen-lamp**） | `op` string 可选默认 `on`（`on`/`off`）；`screen` string 可选默认 `all`（`all` 或 序号，支持逗号列表如 `0,1`，与 `display.screens` 的 index 同序）；`color` string 可选默认 `white`（`white`/`warm`/颜色名/`#RRGGBB`/`R,G,B`） | `lamp.ps1`：找 `D:\Program Files\screen-lamp\screen-lamp.exe` / `C:\Program Files\screen-lamp\screen-lamp.exe`（或 `BROADCAST_LAMP_EXE`）；`on` 先 `screen-lamp off` 关旧灯，再按 screen 逐屏 `Start-Process on --screen N --color ...`（`all` → `--all`）；`off` 同步跑并回传其 JSON | `lamp.sh`：`/Applications/screen-lamp/ScreenLamp.app`，`open -n --args on ...`；`off` 同步 | `lamp.sh`：`setsid screen-lamp on ... &`；`off` 同步 |
| `device.lock` | 设备锁（调用本机已部署的外部工具 **windowLock.exe / macLock**；只锁指定物理设备，无常驻） | `op` string 可选默认 `status`（`status`/`list` 读状态；`on`/`off` 锁/解锁）；`target` string 可选默认 `builtin`（Windows：`builtin`/group `usb:3151:3020:00`/`i8042:builtin`/设备 key；macOS：控制台直接传真实 group，内置键盘 `0x05ac:0x0281`、内置触控板 `0x05ac:0x0281:13:12`） | `lock.ps1`：找 `D:\Program Files\device_lock\windowLock.exe` / `C:\Program Files\device_lock\windowLock.exe` / `C:\Users\86150\bin\windowLock.exe` / `%USERPROFILE%\bin\windowLock.exe`（或 `BROADCAST_DEVICELOCK_EXE`），原样透传 tool 的 JSON；`on/off` 会弹 UAC，内置需重启生效、外接 HID 即时 | `lock.sh`：`/Applications/bin/macLock` / `/Applications/macLock/bin/macLock`（或 `BROADCAST_DEVICELOCK_EXE`）；`status/list` 直接调；`on/off` 若 target 是 trackpad/触控板或 `:13:12` 触控板 key → **先本机直接执行** `macLock -on/-off <target>`（失败才回退 Terminal.app）；键盘仍经 Terminal.app 绕过 TCC | `lock.sh`：返回 `code:4 device lock not supported on linux` |

亮度只对**实际能回读的屏**算成功（回读失败 = `ok:false` + `no DDC/CI response`），
`all` 部分成功时 `code:0, msg:"ok (partial: 1/2 screens)"`；屏幕不存在时
`code:4` 且 `result.screens` 给出所有屏的清单（序号/名字/是否可控/当前亮度）——查屏靠它。

查询型命令（如 `display.screens`）由调用方在 `/api/actions/invoke` 里带 `"quiet": true`：
照常返回 results，但不进“最近操作”历史、不改进度记忆、不推 SSE。

> 现状备注（sun 台式机）：`\\.\DISPLAY1` = Redmi Monitor（XMI23C3，竖屏）不响应 DDC/CI
> （`0xC0262589`，通常到显示器 OSD 里开 DDC/CI 即可）；`\\.\DISPLAY2` = HKC S2716 正常可控。
> turtle（MacBook Air M1，仅内置屏）：`index 0` 可控。
>
> 预设音频资源：`src/commands/audio.play/presets/` 仍随 exe 嵌入供 hub 提供下载，但启动时
> `sync_builtin(include_presets)` 对 hub=true 写入本机，对 agent=false 跳过 presets（保留本地缓存）；
> agent 在启动/执行 `audio.play`/`audio.presets` 前若本地无缓存才向 hub `/api/presets` 拉取。
> `display.backlight` 不依赖 DDC：Windows 多屏逐屏禁用/恢复显示输出，因此 Redmi 和 S2716 都可独立真关背光；
> macOS 内置屏 `list` 返回 `builtin-1`，亮度 0 = 关背光。

## 统一规则

**参数统一**：每个命令的 `params` 在 `command.json` 里声明一次，所有平台共用；
参数类型/范围/长度在广播站侧校验，未声明的参数直接拒。

**输出统一**：命令的输出结构统一为

```json
{ "code": 0, "msg": "ok", "result": { } }
```

- `code`：`0` = 成功；非 `0` 失败。命令自己可以返回任意非零（通常用进程退出码）
- `msg`：一句话说明（成功可 `"ok"`，失败写原因）
- `result`：结构化数据，**可以为 `null` 或空对象**
- **命令怎么给**：把这三字段的 JSON 打到 stdout（整段 stdout，或 stdout 最后一行）。
  例（PowerShell）：`Write-Output '{"code":0,"msg":"ok","result":{"volume":40}}'`
- **没按格式输出**：广播站兜底包成统一结构 —— 退出码 0 → `{code:0, msg:<stdout文本>, result:null}`；
  退出码非 0 → `{code:<退出码>, msg:<stderr或stdout文本>, result:null}`

广播站自己产生的错误码：

| code | 含义 |
|---|---|
| `0` | 成功 |
| `>0` | 命令自己返回的码（或进程退出码） |
| `-1` | 启动进程失败 / 内部错误 |
| `-2` | 参数校验失败（缺参、超范围、未声明参数…） |
| `-3` | 执行超时（`timeout_ms`，超时直接杀进程） |
| `-4` | 本机没有该命令 / 当前平台未实现（`not_supported`） |
| `-5` | 设备离线（hub 判定，25s 无心跳） |
| `-6` | 未知设备（hub 判定） |

## 跨平台优先

命令按「**优先跨平台，必要时分平台**」组织：

1. **优先**：一条命令三端都能用 → `exec` 写一个 argv 数组（如 `["brightnessctl","set","{level}%"]`）
   或一个能在三端跑的脚本。
2. **必须分端**：`exec` 写按平台的对象（`windows` / `macos` / `linux` / `default`）；
   平台需要的脚本/资源放该命令下的 `<平台>/` 子目录（`windows/`、`macos/`、`linux/`），
   在模板里用 `{CMD_DIR}/<平台>/xxx` 引用。
3. 某个平台实在做不了 → 那个平台**省略不写**：那台上该 action 仍会出现在列表里，
   调用时返回 `code:-4, msg:"<action>: 当前平台(...)没有定义 exec"`（不要假装成功）。
4. 平台之间**参数和输出结构不能变**（只能内部实现不同）。

## 一条命令的结构

```
src/commands/
└── <action>/                  ← 目录名就是 action 名（如 display.brightness）
    ├── command.json           ← 命令定义（必须）
    ├── windows/set_brightness.ps1
    ├── macos/brightness.sh
    └── linux/brightness.sh    ← 资源按平台分子目录（可选）
```

`command.json` 字段：

| 字段 | 必填 | 说明 |
|---|---|---|
| `desc` | 是 | 一句话说明（控制台 / `/api/devices` 显示） |
| `params` | 否 | 参数声明：键 = 参数名；值 = `{ "type": "int", "min": 0, "max": 100 }` / `{ "type": "string", "max_len": 1000 }`；加 `"required": false` 变可选，加 `"default": "all"` 给缺省值 |
| `exec` | 是 | **argv 数组**（跨平台）或**按平台的对象** `{"windows":[...],"macos":[...],"linux":[...],"default":[...]}` |
| `timeout_ms` | 否 | 超时后杀子进程，默认 10000 |

占位符（写在 `exec` 任意元素里）：

| 占位符 | 替换成 |
|---|---|
| `{参数名}` | 该参数的值（校验过的；可选参数缺省用 `default`，string 没写 default 给空串） |
| `{CMD_DIR}` | 本机该命令的部署目录：`<config_dir>/tools/<action>`（脚本就放这） |
| `{TOOLS_DIR}` | `<config_dir>/tools` |

执行约束（`src/tools.rs`）：

- **不经过 shell**：`exec` 是 argv 数组，`Command::new(argv[0]).args(argv[1..])` 直接执行。
  参数是独立 argv，拼不进命令本身（脚本自己的 `$1` 也请当数据用，别 `eval`）。
- 只允许执行 `tools.json` 里声明过的 action；本机没有的 = `-4 not_supported`。
- 参数先按 `params` 校验（类型 / 范围 / 长度；未声明参数直接拒）。

## 加一条新命令

**方式一（进项目、跟着广播站发给所有终端）**：

1. 在 `src/commands/` 下新建 `<action>/command.json`（+ 需要的话 `<action>/<平台>/xxx` 脚本）
2. `cargo build --release`（`build.rs` 会把 `src/commands/` 全部嵌进 exe）
3. 把新 exe 发到各台并重启 → 启动时 `sync_builtin()` 自动写 `tools.json` + 把脚本落到 `tools/<action>/`
4. 控制台/`/api/devices` 里立即出现这个 action

**方式二（只给某台加，不进项目）**：直接在那台的 `~/.broadcast_station/tools.json` 里
加一个同格式条目（`exec` 数组 / 按平台对象均可，支持同样占位符），保存即生效（每次执行重读盘）。

## 启动时的合并规则（`src/tools.rs::sync_builtin`）

```
最终 tools.json = 本机已有条目  ←覆盖←  src/commands/ 里的内置条目
```

- 内置命令每次启动按 exe 里的版本覆盖同名条目（**不要直接改内置命令的 tools.json 条目**：
  要么改 `src/commands/` 重新发版，要么复制成新 action 名自己维护）
- 本机自己加的其他 action 永远保留
- 内置命令的脚本没变就不重写（比较内容）
