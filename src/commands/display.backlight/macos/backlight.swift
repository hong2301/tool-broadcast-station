import Foundation
import CoreGraphics
import Darwin

// 用法: swift backlight.swift <list|on|off> [screen|all] [statePath]
// 内置屏用 DisplayServices 私有框架设绝对亮度：0 = 关背光，on 恢复上次亮度。
// 输出统一 JSON: {"code":0,"msg":"ok","result":{...}}

func out(_ obj: [String: Any]) {
    if let data = try? JSONSerialization.data(withJSONObject: obj, options: []),
       let s = String(data: data, encoding: .utf8) {
        print(s)
    } else {
        print("{\"code\":-1,\"msg\":\"json encode failed\",\"result\":null}")
    }
}

let args = CommandLine.arguments
let op = (args.count >= 2 ? args[1] : "list").lowercased()
let screenArg = (args.count >= 3 ? args[2] : "all").trimmingCharacters(in: .whitespaces)
let statePath = args.count >= 4 ? args[3] : ""

typealias SetFn = @convention(c) (CGDirectDisplayID, Float) -> Int32
typealias GetFn = @convention(c) (CGDirectDisplayID, UnsafeMutablePointer<Float>) -> Int32

let fw = "/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices"
guard let h = dlopen(fw, RTLD_NOW),
      let sym = dlsym(h, "DisplayServicesSetBrightness") else {
    out(["code": -4, "msg": "DisplayServices unavailable", "result": NSNull()])
    exit(0)
}
let setFn = unsafeBitCast(sym, to: SetFn.self)
guard let getSym = dlsym(h, "DisplayServicesGetBrightness") else {
    out(["code": -4, "msg": "DisplayServicesGetBrightness unavailable", "result": NSNull()])
    exit(0)
}
let getFn = unsafeBitCast(getSym, to: GetFn.self)

var online = [CGDirectDisplayID](repeating: 0, count: 16)
var count: UInt32 = 0
CGGetOnlineDisplayList(UInt32(online.count), &online, &count)
let displays = Array(online.prefix(Int(count)))

func readLevel(_ d: CGDirectDisplayID) -> Int? {
    var cur: Float = -1
    let r = getFn(d, &cur)
    if r == 0 && cur >= 0 { return Int((cur * 100).rounded()) }
    return nil
}

func screenId(_ d: CGDirectDisplayID) -> String {
    return (CGDisplayIsBuiltin(d) != 0 ? "builtin-" : "ext-") + String(d)
}

func screenName(_ d: CGDirectDisplayID, _ idx: Int) -> String {
    return CGDisplayIsBuiltin(d) != 0 ? "内置屏" : "外接屏 \(idx + 1)"
}

let useDisplays = displays.filter { CGDisplayIsBuiltin($0) != 0 || readLevel($0) != nil }

func listScreens() -> [[String: Any]] {
    var res: [[String: Any]] = []
    for (i, d) in useDisplays.enumerated() {
        let lv = readLevel(d)
        let off = (lv == 0)
        res.append([
            "id": screenId(d),
            "index": i,
            "display_id": Int(d),
            "builtin": CGDisplayIsBuiltin(d) != 0,
            "name": screenName(d, i),
            "method": "brightness",
            "off": off,
            "backlight_off": off,
            "brightness": lv.map { $0 as Any } ?? NSNull()
        ])
    }
    return res
}

if op == "list" {
    let sc = listScreens()
    var allOff = !sc.isEmpty
    for s in sc { if (s["off"] as? Bool) != true { allOff = false; break } }
    out(["code": 0, "msg": "ok", "result": ["op": "list", "screens": sc, "all_off": allOff]])
    exit(0)
}
if op != "on" && op != "off" {
    out(["code": 2, "msg": "bad op (list|on|off)", "result": NSNull()])
    exit(0)
}

// 读取/保存上次亮度
var lasts: [String: Int] = [:]
if !statePath.isEmpty,
   let data = FileManager.default.contents(atPath: statePath),
   let parsed = try? JSONSerialization.jsonObject(with: data),
   let obj = parsed as? [String: Any],
   let raw = obj["last"] as? [String: Any] {
    for (k, v) in raw {
        if let n = v as? NSNumber { lasts[k] = n.intValue }
        else if let n = v as? Int { lasts[k] = n }
    }
}
func saveState() {
    guard !statePath.isEmpty else { return }
    let obj: [String: Any] = ["version": 1, "last": lasts]
    if let data = try? JSONSerialization.data(withJSONObject: obj, options: []) {
        try? data.write(to: URL(fileURLWithPath: statePath), options: .atomic)
    }
}

var selected: [(Int, CGDirectDisplayID)] = []
let want = screenArg.isEmpty || screenArg.lowercased() == "all" ? "all" : screenArg
for (i, d) in useDisplays.enumerated() {
    if want == "all" || want == screenId(d) || want == String(i) || want == String(d) || want.caseInsensitiveCompare(screenName(d, i)) == .orderedSame {
        selected.append((i, d))
    }
}
if selected.isEmpty {
    out(["code": 4, "msg": "screen not found: \(screenArg)", "result": ["screens": listScreens()]])
    exit(0)
}

var results: [[String: Any]] = []
var okCount = 0
for (idx, d) in selected {
    let sid = screenId(d)
    let before = readLevel(d)
    var ok = false
    var off = false
    var err: String? = nil
    if op == "off" {
        if let b = before, b > 0 { lasts[sid] = b }
        let r = setFn(d, 0.0)
        usleep(250000)
        let after = readLevel(d)
        off = (after == 0)
        ok = (r == 0 && off)
        if r != 0 { err = "set failed (return \(r))" }
        else if !off { err = "brightness read-back not zero" }
    } else {
        let saved = lasts[sid] ?? 60
        let target = max(1, min(100, saved))
        let r = setFn(d, Float(target) / 100.0)
        usleep(200000)
        let after = readLevel(d)
        off = (after == 0)
        ok = (r == 0 && after != nil && off == false)
        if r != 0 { err = "set failed (return \(r))" }
        else if after == nil { err = "brightness read-back failed" }
        else if off { err = "brightness still zero" }
    }
    var entry: [String: Any] = [
        "id": sid,
        "index": idx,
        "display_id": Int(d),
        "builtin": CGDisplayIsBuiltin(d) != 0,
        "name": screenName(d, idx),
        "method": "brightness",
        "off": off,
        "backlight_off": off,
        "ok": ok,
        "brightness": readLevel(d).map { $0 as Any } ?? NSNull()
    ]
    if let e = err { entry["error"] = e }
    results.append(entry)
    if ok { okCount += 1 }
}
saveState()
let msg = okCount == selected.count ? "ok" : (okCount > 0 ? "partial: \(okCount)/\(selected.count) screens" : "failed")
let code = okCount > 0 ? 0 : 2
out(["code": code, "msg": msg, "result": ["op": op, "screens": results]])
