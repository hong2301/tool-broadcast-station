# HTTP API（v0.2 已实现）

hub 监听 `listen`（默认 `0.0.0.0:45790`）。所有请求/响应都是 JSON（控制台页面和 SSE 除外）。
**当前无鉴权**——只放在可信局域网 / Tailscale 里用。

---

## 1. 控制台

### `GET /`
返回内嵌的 `console.html`（`text/html`）。

---

## 2. 状态 / 查询

### `GET /api/status`
```json
{ "ok": true, "role": "hub", "name": "comet", "version": "0.2.0",
  "devices": 3, "online": 3, "uptime_s": 3600 }
```

### `GET /api/devices`
```json
{ "ok": true, "devices": [
  { "id": "7f9a70e455dc", "name": "sun", "os": "windows",
    "online": true, "last_seen_ms": 120,
    "tools": [
      { "action": "audio.volume", "desc": "设置系统音量（0-100）",
        "params": [ { "name": "level", "type": "int", "min": 0, "max": 100 } ] },
      { "action": "audio.speak", "desc": "用系统语音朗读一段文字",
        "params": [ { "name": "text", "type": "string", "max_len": 1000 } ] }
    ] }
]}
```
- `online`：最近 25s 内有过 poll / report。
- `tools` 只包含**描述**（action / desc / params 约束），不包含 `exec` 命令本身。

### `GET /api/history`
最近 100 条指令记录（新的在前）：
```json
{ "ok": true, "history": [
  { "command_id": "752390c58b99cee5", "action": "audio.volume",
    "params": { "level": 40 }, "at": 1797452380439, "expect": 3,
    "results": [
      { "device_id": "7f9a...", "name": "sun", "ok": true, "code": 0, "msg": "ok",
        "result": { "volume": 40 }, "ms": 441 }
    ] }
]}
```
`expect` 是目标设备数；`results.len() < expect` 表示还有回执没到。

### `GET /api/state`
控制台「记忆」（hub 落盘到 `<config_dir>/hub_state.json`，重启不丢）：
```json
{ "ok": true,
  "last": { "audio.volume": { "params": { "level": 40 }, "targets": ["7f9a…"], "at": 1797456413782 } },
  "device_last": { "7f9a…::audio.volume": { "level": 40 } } }
```
- `last[action]`：上一次 `invoke` 用的 params / 目标设备 id 列表（控制台刷新后恢复滑块、文本框、勾选）。
- `device_last["<device_id>::<action>"]`：该设备上一次**成功**执行时的 params（设备卡片显示“上次音量”）。
- 变化时 hub 会向 SSE 推 `{"type":"state","last":…,"device_last":…}`。

### `GET /api/events`（SSE）
`text/event-stream`，无事件时每 15s 一个 `: hb` 注释行。事件类型：

```
{"type":"state","last":{…},"device_last":{…}}
{"type":"devices","devices":[…同 /api/devices…]}
{"type":"command","record":{…同 history 里的单条记录…}}
{"type":"blackboard","op":"replace|append","text":"…","added":"…"}
{"type":"progress","task":{…卡片状态…},"log":{…日志行…}}
{"type":"progress_remove","task":"task_id"}
{"type":"wormhole","links":[{name,url,icon,desc}]}
```

---

## 2.5 黑板 / 进度监控 / 虫洞 / 预设资源

### 黑板
- `GET /api/blackboard` → `{"ok":true,"text":"…"}`
- `POST /api/blackboard` body `{"text":"…"}`：整体替换，落盘 `blackboard.txt` 并 SSE `blackboard`
- `POST /api/blackboard/append` body `{"text":"…"}`：追加到末尾

### 进度监控
- `GET /api/progress` → `{"ok":true,"tasks":[…]}`：任务按创建时间（`started_at`）**降序**（最新在前），已完成（`status=done` 或 `current>=total`）统一排最后；任何任务超过 24h 没有任何更新（`updated_at`，不限状态/含已完成）自动从持久化与返回中清理
- `POST /api/progress`（或 `/api/progress/log`）：一次上报一个 JSON `{task,current,total?,status?,name?,note?,log?,ts?,level?}`
- `POST /api/progress/delete` body `{"task":"id"}`：删除任务卡（该 task 后续上报忽略至 hub 重启）

### 虫洞
- `GET /api/wormhole` → `{"ok":true,"links":[{name,url,icon,desc}]}`（文件缺失时返回内置默认「信任名单」）
- `POST /api/wormhole` body `{"links":[…]}`：保存到 `<config_dir>/wormhole.json` 并 SSE `wormhole`
- `GET /api/wormhole/icon/trust` → 信任名单 app 图标 180×180 PNG

### 预设音频资源
- `GET /api/presets` → `{"ok":true,"presets":[{index,file,name,size}]}`
- `GET /api/presets/file?name=<文件名>` → 二进制音频（agent 本地无缓存时拉取到 `tools/audio.play/presets/`，有缓存不请求）

---

## 3. 统一指令入口

### `POST /api/actions/invoke`

请求：
```json
{ "action": "audio.volume",
  "params": { "level": 40 },
  "targets": ["sun", "comet"],     // 或 "all"；数组元素可以是 device_id 也可以是设备名
  "wait_ms": 3000,                // 最多等多久回执（默认 3000，上限 30000）
  "quiet": false }                 // true = 查询型动作（如 display.screens）：照常返回 results，
                                   //        但不计入历史、不改“上次参数”记忆、不推 SSE
```

响应：
```json
{ "ok": true, "command_id": "752390c58b99cee5", "pending": 0,
  "results": [
    { "device_id": "7f9a70e455dc", "name": "sun", "ok": true,
      "code": 0, "msg": "ok", "result": { "volume": 40 }, "ms": 441 },
    { "device_id": "b2d1...", "name": "comet", "ok": false,
      "code": -4, "msg": "not_supported", "result": null, "ms": 0 }
  ] }
```

- `pending`：`wait_ms` 内还没到的回执数；晚到的回执会补进历史记录并通过 SSE 推送。
- `targets` 里没有任何有效目标 → `400 {"ok":false,"error":"no_targets"}`。
- 缺少 `action` → `400 {"ok":false,"error":"missing action"}`。
- 每条结果统一是 **`{ code, msg, result }`**（`ok` = `code == 0`；`result` 可为 `null`），
  额外带 `device_id / name / ms` 方便聚合。

### 结果里的 `code` / `msg`

| code | `msg` | 含义 |
|---|---|---|
| `0` | `ok` / 命令自己的 | 成功 |
| `>0` | 文本 | 命令自己返回的非零码（或进程退出码；没按格式输出时 msg = 输出文本） |
| `-1` | 文本 | 启动进程失败 / 内部错误 |
| `-2` | 文本 | 参数校验失败（缺参、超范围、未声明参数） |
| `-3` | `执行超时（Nms）` | 超时（杀掉子进程） |
| `-4` | `not_supported` / `…当前平台没有定义 exec` | 该台没有这个 action / 平台未实现 |
| `-5` | `offline` | 目标设备超过 25s 没心跳 |
| `-6` | `unknown_device` | 这个 id / 名字不在设备表里 |

---

## 4. agent ↔ hub

### `POST /api/join`
```json
{ "name": "sun", "os": "windows", "tools": [ …同 devices[].tools… ] }
→ { "ok": true, "device_id": "7f9a70e455dc", "hub": "comet" }
```
请求体可带可选的 `device_id`（带了就用这个 id 注册/覆盖，方便 hub 重启后保留身份）；不带则分配新的 12 位 hex id。agent 收到 409 时会清掉本地 device_id 重新 join。

### `POST /api/agent/report`
```json
{ "device_id": "7f9a70e455dc", "name": "sun", "os": "windows", "tools": […] }
→ { "ok": true }
```
未知 device_id → `409 {"ok":false,"error":"unknown_device"}`（agent 据此重新 join）。
agent 每 8s 调一次，用于更新能力 / 名字 / 在线状态。

### `GET /api/agent/poll?device_id=<id>&wait=10`
长轮询：hub 把请求挂住，直到该设备队列里有指令或 `wait` 秒（上限 30）超时。

```json
→ { "ok": true, "commands": [
      { "command_id": "…", "action": "audio.volume", "params": { "level": 40 } }
    ] }
```
- 超时无指令 → `{"ok":true,"commands":[]}`。
- 未知 device_id → `409 {"ok":false,"error":"unknown_device"}`。
- 同时挂在 hub 上的长轮询会被入队操作立即唤醒（`Condvar::notify_all`）。

### `POST /api/agent/result`
```json
{ "command_id": "…", "device_id": "7f9a70e455dc",
  "code": 0, "msg": "ok", "result": { "volume": 40 }, "ms": 441 }
→ { "ok": true }
```
（兼容只发 `ok` / `output` / `error` 的旧格式，hub 会归一化。）
结果追加进对应记录、唤醒在等回执的 `/api/actions/invoke`、并向 SSE 推一条 `command`。

---

## 5. 错误格式

```json
{ "ok": false, "error": "no_targets" }
```
HTTP 状态：`200` 正常（含 `ok:false` 的 `unknown_device` 之类）；`400` 请求有错；
`404` 路径不存在；`409` agent 的 device_id 不认识。
