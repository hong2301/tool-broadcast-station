---
name: broadcast-progress
description: 向广播站「进度监控」上报任务日志/进度（统一日志模板 + PROGRESS JSON）。当项目需要让自己的任务被广播站进度监控追踪、把运行日志/进度/完成状态推给广播站、或查询当前进度卡时使用；API base 从广播站配置目录 config.json 读取。
---

# 广播站进度监控（progress）

广播站控制台「进度监控」模块显示**任务卡片**：一个任务一张卡，分有总数（进度条/百分比/ETA/速度）和无总数（只显示当前计数）两种。

进度监控**不存数据、不追踪进程/文件**：它只是接收你通过 API 发来的统一模板日志，解析 `PROGRESS` 行后更新内存中的卡片状态（hub 重启即清空，不落盘）。所以任务需要自己持续上报日志；重启 hub 后重新上报即可恢复卡片。

## 1. 统一日志模板

每行一条日志（**一行一条，UTF-8**）：

```
YYYY-MM-DD HH:MM:SS LEVEL <task>: <message>
```

- 时间：本地时间 19 位 `YYYY-MM-DD HH:MM:SS`
- `LEVEL`：`INFO` / `WARN` / `ERROR` / `DEBUG`（也接受 `TRACE` / `WARNING`）
- `<task>`：任务 id（卡片 key；建议只用字母/数字/`_`/`-`/`.`），同一个任务所有行必须一致
- `<message>`：普通日志文本；或特殊进度行：

```
2026-12-19 01:55:26 INFO count_to_36000: PROGRESS {"current":2085,"total":36000,"unit":"个数","status":"running","note":"正在数 2085/36000","name":"计数 1-36000"}
```

`PROGRESS ` 后跟一个 JSON 对象（单行）：

| 字段 | 必填 | 说明 |
|---|---|---|
| `current` | 是 | 当前值（数字，支持小数） |
| `total` | 否 | 总数；**不传/不配置 = 无总数卡片**（不显示进度条和 ETA）。传了就是有总数卡片 |
| `unit` | 否 | 单位，如 `个数` / `轮` / `%` |
| `status` | 否 | `running`（默认）/ `done` / `error` / `paused` / `waiting`；`done` 显示已完成 |
| `note` | 否 | 卡片上的简短状态文字（不要放超长内容） |
| `name` | 否 | 卡片标题（不传则显示 task id） |
| `task` | 否 | 一般不需要；仅兼容旧格式，优先用 `<task>` |

- 普通日志行（非 PROGRESS）：只更新该任务的「最新日志」和最新消息，不改变进度数字。
- 每张卡显示：标题、状态（运行中绿色）、`current [/ total] unit`、百分比（有总数时）、进度条（有总数时）、剩余时间/速度（有总数且 running 且收到 ≥2 次心跳时客户端自动计算）、`note`、最新普通日志（截断）。
- 重新开始同一个 task：发一条普通日志或 `status:"running"` 的新 PROGRESS 会重置 ETA 计算基线。

## 2. API

只有两个接口（都在 hub，无鉴权）：

### 上报日志（写）
`POST {base}/api/progress/log`

三种 body 都支持：
1. JSON 单行：`{"line": "2026-12-19 01:55:26 INFO my_task: ..."}`
2. JSON 批量：`{"lines": ["...", "..."]}`
3. 纯文本：body 直接放日志行（可多行换行分隔；Content-Type 随意）

返回：`{"ok":true,"accepted":1,"ignored":0}`；如果全部行都格式不合法：HTTP 400 `{"ok":false,"error":"invalid_line","accepted":0,"ignored":N}`。

### 查询当前卡片（读）
`GET {base}/api/progress`
→ `{"ok":true,"tasks":[...]}`（内存快照；字段见下）

每张 task 对象：`task,name,current,total,unit,status,note,last_log,last_log_at,started_at,updated_at,first_at,first_current`。

控制台通过 SSE `/api/events` 的 `{"type":"progress","task":{...}}` 实时刷新，不需要轮询。

## 3. 确定 API base（和黑板 skill 相同）

配置目录：环境变量 `BROADCAST_HOME`（非空）否则 `%USERPROFILE%\.broadcast_station`（Windows）/ `~/.broadcast_station`（macOS/Linux）；读其中的 `config.json`：

- `role == "hub"` → `http://127.0.0.1:<listen 端口>`（默认 45790）
- 否则 → `hub_url`（去末尾 `/`）

Python 里可直接调用：

```python
import json, os, urllib.request

def progress_api():
    home = os.environ.get("BROADCAST_HOME") or os.path.join(
        os.environ.get("USERPROFILE") or os.path.expanduser("~"), ".broadcast_station")
    cfg = json.load(open(os.path.join(home, "config.json"), encoding="utf-8"))
    if cfg.get("role") == "hub":
        port = int((cfg.get("listen") or "0.0.0.0:45790").rsplit(":", 1)[-1])
        base = f"http://127.0.0.1:{port}"
    else:
        base = (cfg.get("hub_url") or "").rstrip("/")
    return base + "/api/progress/log"

_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))  # 绕过代理访问局域网 hub

def report(line):
    req = urllib.request.Request(
        progress_api(),
        data=json.dumps({"line": line}, ensure_ascii=False).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        _OPENER.open(req, timeout=0.6).read()
    except Exception:
        pass  # 上报失败不要影响任务本身
```

curl 示例：

```bash
BASE=http://192.168.31.238:45790   # 按配置读取；本机有代理时加 --noproxy '*'
curl -s --noproxy '*' -X POST "$BASE/api/progress/log" \
  -H 'Content-Type: application/json' \
  --data-binary '{"line":"2026-12-19 01:55:26 INFO count_to_36000: PROGRESS {\"current\":2085,\"total\":36000,\"unit\":\"个数\",\"status\":\"running\",\"note\":\"正在数 2085/36000\"}"}'
```

## 4. 接入建议

- 封装一个 `write_log(line)`：**同时**写本地日志文件 + `report(line)`（`report` 吞异常、timeout 0.3~0.8s，不能拖慢任务）。
- 启动时发一条普通 `INFO` 行（如「开始计算…」）；每个进度点发一条普通日志 + 一条 `PROGRESS`（或至少 `PROGRESS`）；完成时发 `status:"done"`（`current` 设为 `total`）；出错发 `status:"error"` + `note`。
- `task` 在整次运行中保持不变；多任务各自用不同 task id。
- 用 `total` 与否区分两种卡：有总数（进度条/百分比/ETA）和无总数（只显示当前计数）。
- 不直接写 hub 内部文件，也不要假设 hub 会持久化——只通过 API 推日志；hub 重启后任务下一行日志会自动重建卡片。
