---
name: broadcast-blackboard
description: 通过广播站黑板 API 读取/修改/追加共享记事本。当用户让你看黑板、把内容写到黑板、追加到黑板、整理或清空黑板，或提到广播站黑板时使用；API base 从广播站配置目录 config.json 读取，不要写死地址。
---

# 广播站黑板（blackboard）

广播站控制台有一个共享记事本「黑板」，内容保存在 hub 配置目录的 `blackboard.txt`，所有打开控制台的设备通过 SSE 实时同步。

## 1. 确定 API base（不要写死 IP）

读取广播站配置目录里的 `config.json`：

- 配置目录：环境变量 `BROADCAST_HOME`（非空时）否则 `%USERPROFILE%\.broadcast_station`（Windows）/ `~/.broadcast_station`（macOS/Linux）
- 关键字段：`role`（`hub` / `agent`）、`hub_url`、`listen`（形如 `0.0.0.0:45790`，端口默认 `45790`）
- base 规则（与 `broadcast_station` CLI 的 `api_base` 一致）：
  - `role == "hub"` → `http://127.0.0.1:<listen 端口>`（本机 hub）
  - 否则 → `hub_url`（去掉末尾 `/`）；若为空回退 `http://127.0.0.1:<listen 端口>`

读取并输出 base 的跨平台示例（bash / Git Bash）：

```bash
python3 - <<'PY'
import json, os
home = os.environ.get("BROADCAST_HOME") or os.path.join(
    os.environ.get("USERPROFILE") or os.path.expanduser("~"), ".broadcast_station")
cfg = json.load(open(os.path.join(home, "config.json"), encoding="utf-8"))
port = int((cfg.get("listen", "").rsplit(":", 1)[-1] or 45790))
base = ("http://127.0.0.1:%d" % port) if cfg.get("role") == "hub" \
    else ((cfg.get("hub_url") or "").rstrip("/") or ("http://127.0.0.1:%d" % port))
print(base)
PY
```

PowerShell（Windows）：

```powershell
$home2 = if ($env:BROADCAST_HOME) { $env:BROADCAST_HOME } else { Join-Path $env:USERPROFILE ".broadcast_station" }
$cfg = Get-Content (Join-Path $home2 "config.json") -Raw -Encoding UTF8 | ConvertFrom-Json
$port = if ($cfg.listen) { [int]($cfg.listen -split ':')[-1] } else { 45790 }
$base = if ($cfg.role -eq 'hub') { "http://127.0.0.1:$port" } elseif ($cfg.hub_url) { $cfg.hub_url.TrimEnd('/') } else { "http://127.0.0.1:$port" }
$base
```

> 如果本机设置了 HTTP 代理，curl 访问本机/内网地址可加 `--noproxy '*'`。

## 2. API（只有三个）

### 读
`GET {base}/api/blackboard`
→ `{"ok":true,"text":"..."}`

### 追加到末尾（推荐，多端安全）
`POST {base}/api/blackboard/append`
body：`{"text":"要追加的内容"}`
→ `{"ok":true,"text":"<追加后的完整文本>"}`
- 服务端原子「读取 + 追加」；若原文非空且结尾无换行、追加串开头也无换行，会自动补一个 `\n`。
- 用户可能正用手机/控制台书写，优先用 append，只加在最后，不会覆盖用户草稿；正在编辑的页面也会把追加段并入末尾而不打断输入。

### 整体替换（覆盖写）
`POST {base}/api/blackboard`
body：`{"text":"新内容"}`
→ `{"ok":true,"text":"新内容"}`
- 会覆盖整篇黑板；清空传 `{"text":""}`。
- 仅在用户明确要求「覆盖 / 重写 / 整理成… / 清空」，或确定没有其他人在编辑时使用；不要用它抢写用户草稿。

## 3. 示例

```bash
# 查看黑板
curl -s "$BASE/api/blackboard"

# 追加一条（推荐）
curl -s -X POST "$BASE/api/blackboard/append" \
  -H 'Content-Type: application/json' \
  --data-binary '{"text":"- 21:30 记得关窗"}'

# 整体替换（谨慎）
curl -s -X POST "$BASE/api/blackboard" \
  -H 'Content-Type: application/json' \
  --data-binary '{"text":"今天待办\n- 关窗"}'
```

## 4. 注意

- JSON 必须 UTF-8；换行用 `\n`。
- 追加内容需要整齐（分段/列表）时，先把文本整理好，再一次 append 完整一段，避免多次碎片追加。
- 返回 `ok:false` 时先检查 base 是否可达、JSON 是否合法；不要偷偷直接改 `blackboard.txt` 文件，优先用 API 以保证落盘和 SSE 同步。
- 黑板正文可能为空；读操作总是返回 `ok:true, text`。
