import Foundation
import CoreGraphics
import Darwin

// 用法:
//   swift brightness.swift list                        → 列全部屏 {"code":0,...,"screens":[...]}
//   swift brightness.swift <0-100> [all|<index>|<displayID>] → 设亮度
// 用私有框架 DisplayServices 设内置屏绝对亮度（不需要装任何工具）。
// 输出统一 JSON: {"code":0,"msg":"ok","result":{"screens":[...]}}

func out(_ obj: [String: Any]) {
    if let data = try? JSONSerialization.data(withJSONObject: obj, options: []),
       let s = String(data: data, encoding: .utf8) {
        print(s)
    } else {
        print("{\"code\":-1,\"msg\":\"json encode failed\",\"result\":null}")
    }
}

let args = CommandLine.arguments
let isList = args.count >= 2 && args[1] == "list"

typealias SetFn = @convention(c) (CGDirectDisplayID, Float) -> Int32
typealias GetFn = @convention(c) (CGDirectDisplayID, UnsafeMutablePointer<Float>) -> Int32

let fw = "/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices"
guard let h = dlopen(fw, RTLD_NOW), let sym = dlsym(h, "DisplayServicesSetBrightness") else {
    out(["code": -4, "msg": "DisplayServices unavailable", "result": NSNull()])
    exit(0)
}
let setFn = unsafeBitCast(sym, to: SetFn.self)
let getFn: GetFn? = dlsym(h, "DisplayServicesGetBrightness").map { unsafeBitCast($0, to: GetFn.self) }

// 列在线显示器
var online = [CGDirectDisplayID](repeating: 0, count: 16)
var count: UInt32 = 0
CGGetOnlineDisplayList(UInt32(online.count), &online, &count)
let displays = Array(online.prefix(Int(count)))

func readLevel(_ d: CGDirectDisplayID) -> Int? {
    guard let g = getFn else { return nil }
    var cur: Float = -1
    let r = g(d, &cur)
    if r == 0 && cur >= 0 { return Int((cur * 100).rounded()) }
    return nil
}

// 全部屏的信息（display.screens / 查屏用）
var allInfo: [[String: Any]] = []
for (i, d) in displays.enumerated() {
    let lv = readLevel(d)
    let builtin = CGDisplayIsBuiltin(d) != 0
    allInfo.append([
        "index": i,
        "display_id": Int(d),
        "builtin": builtin,
        "controllable": builtin || lv != nil,
        "brightness": lv.map { $0 as Any } ?? NSNull(),
    ])
}

if isList {
    out(["code": 0, "msg": "ok", "result": ["screens": allInfo]])
    exit(0)
}

guard args.count >= 2, let lvl = Double(args[1]) else {
    out(["code": -2, "msg": "bad level", "result": NSNull()])
    exit(0)
}
let screenArg = args.count >= 3 ? args[2] : "all"
let value = Float(max(0.0, min(100.0, lvl)) / 100.0)

// 解析 screen: all / index(0-based) / displayID
let sel = screenArg.trimmingCharacters(in: .whitespaces)
var targets: [CGDirectDisplayID] = []
var selectAll = false
if sel.isEmpty || sel == "all" {
    targets = displays
    selectAll = true
} else if let idx = Int(sel), idx >= 0, idx < displays.count {
    targets = [displays[idx]]
} else if let id = UInt32(sel), displays.contains(id) {
    targets = [id]
}

let matched = selectAll || !targets.isEmpty
if !matched {
    let safe = sel.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
    out(["code": 4, "msg": "screen not found: \(safe)", "result": ["screens": allInfo]])
    exit(0)
}

var screens: [[String: Any]] = []
var anyOk = false
for (i, d) in displays.enumerated() {
    if !(selectAll || targets.contains(d)) { continue }
    let r = setFn(d, value)
    let after = readLevel(d)
    // 只有回读成功才算真的成功（外接屏 DisplayServices 一般不管）
    let ok = (r == 0 && after != nil)
    if ok { anyOk = true }
    var entry: [String: Any] = [
        "index": i,
        "display_id": Int(d),
        "builtin": CGDisplayIsBuiltin(d) != 0,
        "ok": ok,
        "return": Int(r),
        "brightness": after.map { $0 as Any } ?? NSNull(),
    ]
    if !ok {
        entry["error"] = (r != 0) ? "set failed (return \(r))" : "no read-back (no brightness control)"
    }
    screens.append(entry)
}

if anyOk {
    let okCount = screens.filter { ($0["ok"] as? Bool) == true }.count
    let msg = okCount < screens.count ? "ok (partial: \(okCount)/\(screens.count) screens)" : "ok"
    out(["code": 0, "msg": msg, "result": ["screens": screens]])
} else {
    out(["code": 2, "msg": "no controllable display (external monitors need DDC tools like m1ddc)",
         "result": ["screens": screens, "all": allInfo]])
}
