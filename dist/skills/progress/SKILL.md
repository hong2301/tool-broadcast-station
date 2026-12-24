---
name: broadcast-progress
description: 向广播站「进度监控」汇报任务进度与日志（一次 API 一次 JSON）。当用户要求给任务写「可追踪 / 可监控的日志」、让任务进度能在广播站进度监控里看到、上报进度/完成/错误/日志、或查询当前进度卡时使用；API base 从广播站配置目录 config.json 读取。
---

# 广播站进度监控（progress）

广播站控制台「进度监控」显示任务卡片：一个任务一张卡，分**有总数**（进度条 + 百分比 + 预计耗时/完成时间/速率）和**无总数**（只显示当前数值）两种。点击卡片任意位置展开/收起日志详情；≤2 个任务默认展开，≥3 默认收起；有总数任务达到/超过总数后状态点变蓝。

卡片排序：按创建时间（`started_at`）**降序（最新创建的在最前面）**；已完成（`status=done` 或 `current>=total`）统一排在最后（已完成内部也按创建时间降序）。任何任务超过 **24 小时没有任何更新**（从最后更新 `updated_at` 起算，不论状态、含已完成）都自动消失（hub 持久化与 `/api/progress` 同步清理，控制台也有到期定时器）。

进度监控**不读文件、不追踪进程**；hub 会把每个任务的最新状态和最近 120 条日志（`logs`）持久化到 `<config_dir>/progress.json`，重启 hub 后卡片自动恢复。任务需要自己在每次更新时调用 API。

> 何时用本 skill：用户说「需要一份可追踪/可监控的日志」「这个任务要能在进度监控里看到」「给脚本加进度上报」「把日志/进度接到广播站」时，按下面方式在任务每次更新时发 **一次 POST、一个 JSON**。

## 1. 汇报接口（推荐：一次 API 一次 JSON）

`POST {base}/api/progress`，body 为一个 JSON 对象：

```json
{
  "ts": "2026-12-19 02:05:01",
  "task": "count_to_36000",
  "name": "计数 1-36000",
  "current": 2044,
  "total": 36000,
  "status": "running",
  "note": "正在数 2044/36000",
  "log": "数到 2044",
  "level": "INFO"
}
```

| 字段 | 必填 | 说明 |
|---|---|---|
| `task` | 是 | 任务 id（卡片 key；同任务始终一致） |
| `current` | 是 | 当前进度数值（数字，支持小数） |
| `total` | 否 | 总数；**不传 = 无总数卡**（没有进度条/ETA）；传了 = 有总数卡 |
| `name` | 否 | 卡片标题（不传用 task id） |
| `status` | 否 | `running`（默认）/ `done` / `error` / `paused` / `waiting` |
| `note` | 否 | 简短状态说明 |
| `log` | 否 | 本次上报要在「日志详情」里显示的一行文本（不传则回退 `note`；也没有则用进度 JSON） |
| `ts` | 否 | `YYYY-MM-DD HH:MM:SS` 本地时间；不传用 hub 接收时间显示 |
| `level` | 否 | `INFO`（默认）/ `WARN` / `ERROR` / `DEBUG` |

- **一次更新只发一次 API、一个 JSON**；日志详情每次只增加一行（由 `log` 文本决定），不要再单独发普通日志行 + PROGRESS 行。
- 返回：`{"ok":true,"task":"count_to_36000"}`；参数错误返回 HTTP 400（`missing_task` / `invalid_current` / `bad_json`）。
- 有总数卡前端会根据首次与最近一次 `current/时间` 算平均速率和 ETA（`预9h25m(19日02:13) 1.0/s`），所以每秒/每几秒稳定上报一次即可。

### curl 示例

```bash
BASE=http://192.168.31.238:45790   # 按配置读取；本机有代理时加 --noproxy '*'
curl -s --noproxy '*' -X POST "$BASE/api/progress" \
  -H 'Content-Type: application/json' \
  --data-binary '{"task":"count_to_36000","name":"计数 1-36000","current":2044,"total":36000,"status":"running","note":"正在数 2044/36000","log":"数到 2044"}'
```

### Python 辅助函数

```python
import json, os, time, urllib.request

def progress_api():
    home = os.environ.get("BROADCAST_HOME") or os.path.join(
        os.environ.get("USERPROFILE") or os.path.expanduser("~"), ".broadcast_station")
    try:
        cfg = json.load(open(os.path.join(home, "config.json"), encoding="utf-8"))
    except Exception:
        return ""
    if cfg.get("role") == "hub":
        port = int((cfg.get("listen") or "0.0.0.0:45790").rsplit(":", 1)[-1])
        base = f"http://127.0.0.1:{port}"
    else:
        base = (cfg.get("hub_url") or "").rstrip("/")
    return (base + "/api/progress") if base else ""

_API = progress_api()
_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))  # 绕过代理访问局域网 hub

def report(payload):
    if not _API:
        return
    payload.setdefault("ts", time.strftime("%Y-%m-%d %H:%M:%S"))
    try:
        req = urllib.request.Request(
            _API,
            data=json.dumps(payload, ensure_ascii=False).encode("utf-8"),
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        _OPENER.open(req, timeout=0.6).read()
    except Exception:
        pass  # 上报失败不要影响任务本身
```

用法示例：

```python
report({"task": "my_task", "name": "我的任务", "current": 10, "total": 100,
        "status": "running", "note": "处理第 10 项", "log": "已完成第 10 项"})
# 完成：
report({"task": "my_task", "name": "我的任务", "current": 100, "total": 100,
        "status": "done", "note": "已完成", "log": "全部完成"})
# 出错：
report({"task": "my_task", "current": 42, "total": 100,
        "status": "error", "note": "失败", "log": "错误：..."})
```

## 2. 读取/查询

`GET {base}/api/progress` → `{"ok":true,"tasks":[...]}`（持久化快照，按创建时间降序且已完成置底，每个任务带最近 `logs`；hub 重启不丢）。控制台通过 SSE `/api/events` 的 `{"type":"progress","task":...,"log":...}` 实时更新，无需轮询。

## 3. 兼容旧的行日志模板（不推荐新项目使用）

`POST {base}/api/progress/log` 仍接受统一日志文本行（`YYYY-MM-DD HH:MM:SS LEVEL <task>: <message>`，message 可为 `PROGRESS {...}`），body 可为 `{"line":"..."}` / `{"lines":[...]}` / 纯文本；但**每条普通日志 + 每条 PROGRESS 会各占一条日志详情**，所以新项目请直接用上面的单 JSON 汇报接口。

## 4. 接入建议

- 把 `report(payload)` 包成 `w(payload)`，每次进度/日志更新调用一次（1 次 HTTP、1 个 JSON）；本地日志文件照旧写（本地写普通日志+PROGRESS 两行没问题，但**只把其中一次 POST 到 API**，`log` 放普通日志文案）。
- `task` 全程不变；多任务各自不同 task id；`total` 决定卡片类型（有/无总数）。
- `log` 控制点击卡片后日志详情里显示的那一行；不要塞过大的内容（例如 π 的 300 位可以只放前一段）；`note` 保持简短。
- 不必传 `unit`（卡片不显示单位）；不要直接改 hub 内部文件；hub 会持久化任务卡与日志（重启 hub 不丢），但删除卡片后同一 `task` 后续上报会被忽略直到 hub 重启，重新跑同一任务建议换个新 `task` id。
- 完成时建议 `current` 设为 `total`、`status:"done"`；出错用 `status:"error"` + `log` 写原因；暂停用 `status:"paused"`。
- 一次更新发多行（普通日志 + PROGRESS）会变成两条日志；新接入统一用单 JSON 接口即可。
