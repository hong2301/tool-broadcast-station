# 命令库（src/commands/）

广播站的**内置小功能**放这里：**一条命令 = 一个目录**，随 exe 一起发布，
启动时自动部署到每台终端（写进那台的 `~/.broadcast_station/tools.json` 和
`~/.broadcast_station/tools/<action>/`），终端**开箱即用**。

> 大功能 / 平台相关 / 第三方工具**不放这里**：由各自在本机维护，
> 直接改本机 `~/.broadcast_station/tools.json`（同一套格式）。内置命令和本机命令
> 共用一个名字空间，`tools.json` 里除了内置的之外都保留不动。

## 现有命令

| action | 说明 | 参数 | windows | macos | linux |
|---|---|---|---|---|---|
| `audio.volume` | 设置系统音量（0-100） | `level` int 0..100 | `powershell -File windows/set_volume.ps1`（COM `IAudioEndpointVolume`） | `osascript -e "set volume output volume {level}"` | `amixer sset Master {level}%` |
| `audio.speak` | 用系统语音朗读一段文字 | `text` string ≤1000 | `powershell -File windows/speak.ps1`（`System.Speech`） | `say {text}` | `spd-say {text}` |

## 一条命令的固定格式

```
src/commands/
└── <action>/                  ← 目录名就是 action 名（如 audio.volume）
    ├── command.json           ← 命令定义（必须）
    └── windows/set_volume.ps1 ← 该命令自己的脚本等资源（按平台分子目录，可选）
```

`command.json` 字段：

| 字段 | 必填 | 说明 |
|---|---|---|
| `desc` | 是 | 一句话说明（控制台 / `/api/devices` 显示） |
| `params` | 否 | 参数声明。键 = 参数名；值 = `{ "type": "int", "min": 0, "max": 100 }` 或 `{ "type": "string", "max_len": 1000 }`；可加 `"required": false` |
| `exec` | 是 | **argv 数组**（字符串数组），或**按平台的对象** `{ "windows": [...], "macos": [...], "linux": [...] }`（也可以有个 `"default"`） |
| `timeout_ms` | 否 | 超时后杀掉子进程，默认 10000 |

占位符（在 `exec` 的任意元素里）：

| 占位符 | 替换成 |
|---|---|
| `{参数名}` | 该参数的值（调用方传的；未声明的参数会被拒） |
| `{CMD_DIR}` | 本机该命令的部署目录：`<config_dir>/tools/<action>`（放脚本的地方） |
| `{TOOLS_DIR}` | `<config_dir>/tools` |

约束（`src/tools.rs`）：

- **不经过 shell**：`exec` 是 argv 数组，`Command::new(argv[0]).args(argv[1..])` 直接执行。
  参数是独立 argv，拼不进命令本身。
- 只允许执行 `tools.json` 里声明过的 action；本机没有的 action 调用方会收到 `not_supported`。
- 参数先按 `params` 声明校验（类型 / 范围 / 长度），未声明的参数直接拒。

## 加一条新命令

**方式一（进项目、跟着广播站发给所有终端）**：

1. 在 `src/commands/` 下新建 `<action>/command.json`，需要脚本就放 `<action>/<平台>/xxx`（如 `windows/xxx.ps1`）
2. `cargo build --release`（`build.rs` 会把 `src/commands/` 全部嵌进 exe）
3. 把新 exe 发到各台并重启 → 启动时自动 `sync_builtin()`：写 `tools.json` + 把脚本落到 `tools/<action>/`
4. 控制台/`/api/devices` 里立即出现这个 action

**方式二（只给某台加，不进项目）**：直接在那台的 `~/.broadcast_station/tools.json` 里
加一个同名格式的条目（`exec` 数组 / 按平台对象均可，也支持 `{CMD_DIR}`、`{TOOLS_DIR}`），
保存即生效（每次执行都重新读盘，不用重启）。

## 启动时的合并规则（`src/tools.rs::sync_builtin`）

```
最终 tools.json = 本机已有条目  ←覆盖←  src/commands/ 里的内置条目
```

- 内置命令每次启动都会按 exe 里的版本覆盖写入（所以**不要直接改内置命令的 tools.json 条目**，
  要么改 `src/commands/` 重新发版，要么复制成新 action 名自己维护）
- 本机自己加的其他 action 永远保留
- 内置命令的脚本没变就不重写（比较内容）
