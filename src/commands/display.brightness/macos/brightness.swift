import Foundation
import CoreGraphics
import Darwin

// 用法: swift brightness.swift <0-100> [all|<index>|<displayID>]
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
guard args.count >= 2, let lvl = Double(args[1]) else {
    out(["code": -2, "msg": "bad level", "result": NSNull()])
    exit(0)
}
let screenArg = args.count >= 3 ? args[2] : "all"
let value = Float(max(0.0, min(100.0, lvl)) / 100.0)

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

var screens: [[String: Any]] = []
var matched = false
for (i, d) in displays.enumerated() {
    let selected = selectAll || targets.contains(d)
    guard selected else { continue }
    matched = true
    let r = setFn(d, value)
    var cur: Float = -1
    if let g = getFn { _ = g(d, &cur) }
    screens.append([
        "index": i,
        "display_id": Int(d),
        "builtin": CGDisplayIsBuiltin(d) != 0,
        "ok": r == 0,
        "return": Int(r),
        "brightness": cur >= 0 ? Int((cur * 100).rounded()) : NSNull(),
    ])
}

if !matched {
    let safe = sel.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
    out(["code": 4, "msg": "screen not found: \(safe)", "result": NSNull()])
    exit(0)
}

let anyOk = screens.contains { ($0["ok"] as? Bool) == true }
if anyOk {
    out(["code": 0, "msg": "ok", "result": ["screens": screens]])
} else {
    out(["code": 2, "msg": "no controllable display (external monitors need DDC tools like m1ddc)", "result": ["screens": screens]])
}
