//! macOS 实现：CGEventTap 拦截键盘 + 冻结光标。
//!
//! 为什么不用 NSEvent 全局监听 / 辅助功能 API 去"禁用输入"：
//! - `AXUIElement` 只能改别人的 UI 状态，做不到"吞键"
//! - `CGEventTap` 是本进程内的钩子：进程一死，tap 自动失效，键鼠立刻恢复
//!   （和 Windows 版用低级钩子而不是 BlockInput 是同一个理由）
//!
//! 光标锁定用官方机制 `CGAssociateMouseAndMouseCursorPosition(false)`：物理设备与
//! 光标彻底断开，**零回弹**（warp 拉回方案会有"光标打架"，已废弃）。
//!
//! 代价：它是 WindowServer 的会话级状态，进程被强杀后不会自动恢复（和 Windows 的
//! `ClipCursor` / `BlockInput` 同类）。因此有三道自愈：
//!   1. **启动时无条件 `CGAssociate(true)`** —— 不管上次是否残留，先清干净
//!   2. **锁定期间吞键盘，但放行 Cmd+Option+Esc 并直接解锁** —— 键盘逃生口
//!   3. 组合键（右键+三击左键）本身也能解锁，左右键始终放行
//!
//! 不做"锁定 N 分钟自动解"：用户要在睡觉时长时间锁，超时会破坏用途。
//!
//! ## 权限
//! 必须在「系统设置 → 隐私与安全性 → 辅助功能」里为运行 lockd 的程序授权，
//! 否则 `AXIsProcessTrusted()` 为 false、`CGEventTapCreate` 返回 null。
//! 授权后要**重启 lockd 进程**才生效。

use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::bus;
use crate::state::Shared;
use crate::SHARED;
use crate::CONFIG;

/// 本机触发状态变化后广播给其他机器（回调里扔线程做）
fn broadcast_lock(state: &Shared) {
    if let Some(cfg) = CONFIG.get() {
        bus::send(cfg, &state.host, "lock", "set", state.is_locked());
    }
}

/// 连击窗口：右键按住后，700ms 内左键三次（与 Windows 版一致）
const CLICK_WINDOW: Duration = Duration::from_millis(700);

// ── CGEventType（CGEventTypes.h）────────────────────────────────────────────
const EV_LEFT_DOWN: u32 = 1;
const EV_LEFT_UP: u32 = 2;
const EV_RIGHT_DOWN: u32 = 3;
const EV_RIGHT_UP: u32 = 4;
const EV_MOUSE_MOVED: u32 = 5;
const EV_KEY_DOWN: u32 = 10;
const EV_KEY_UP: u32 = 11;
const EV_FLAGS_CHANGED: u32 = 12;
const EV_SCROLL: u32 = 22;
const EV_OTHER_DOWN: u32 = 25;
const EV_OTHER_UP: u32 = 26;
const EV_TAP_DISABLED_TIMEOUT: u32 = 0xFFFF_FFFE;
const EV_TAP_DISABLED_USER_INPUT: u32 = 0xFFFF_FFFF;

// ── CGEventTapLocation / Placement / Options ────────────────────────────────
/// CGEventField: kCGKeyboardEventKeycode
const FIELD_KEYCODE: u32 = 9;
/// Esc 的 virtual keycode
const KEY_ESC: i64 = 53;
const FLAG_MASK_COMMAND: u64 = 0x0001_0000;
const FLAG_MASK_ALTERNATE: u64 = 0x0008_0000;

const HID_EVENT_TAP: u32 = 0; // kCGHIDEventTap：最靠近硬件的入口
const HEAD_INSERT_EVENT_TAP: u32 = 0; // kCGHeadInsertEventTap
const EVENT_TAP_OPTION_DEFAULT: u32 = 0; // 可修改/吞掉事件

type CGEventRef = *mut c_void;
type CFMachPortRef = *mut c_void;
type CFRunLoopRef = *mut c_void;
type CFRunLoopSourceRef = *mut c_void;
type CFStringRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFIndex = isize;

type CGEventTapCallBack =
    extern "C" fn(proxy: *mut c_void, etype: u32, event: CGEventRef, user_info: *mut c_void) -> CGEventRef;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    /// kAXTrustedCheckOptionPrompt（CFString 常量）
    static kAXTrustedCheckOptionPrompt: *const c_void;
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: Option<CGEventTapCallBack>,
        user_info: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGAssociateMouseAndMouseCursorPosition(connected: i32) -> i32;
    fn CGEventGetFlags(event: CGEventRef) -> u64;
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDictionaryCreate(
        allocator: CFAllocatorRef,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: CFIndex,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *mut c_void;
    fn CFRelease(cf: *const c_void);
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFMachPortCreateRunLoopSource(
        allocator: CFAllocatorRef,
        port: CFMachPortRef,
        order: CFIndex,
    ) -> CFRunLoopSourceRef;
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
    fn CFRunLoopRun();
    static kCFRunLoopCommonModes: CFStringRef;
}

/// tap 句柄。系统因超时/用户输入禁用 tap 时要能重新启用，所以存全局。
static TAP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// 监听的鼠标键类型（左右/中键按下抬起 + 滚轮 + 移动）
fn mouse_mask() -> u64 {
    let types = [
        EV_LEFT_DOWN,
        EV_LEFT_UP,
        EV_RIGHT_DOWN,
        EV_RIGHT_UP,
        EV_MOUSE_MOVED,
        EV_SCROLL,
        EV_OTHER_DOWN,
        EV_OTHER_UP,
    ];
    types.iter().fold(0u64, |m, t| m | (1u64 << t))
}

/// 监听的键盘类型
fn keyboard_mask() -> u64 {
    let types = [EV_KEY_DOWN, EV_KEY_UP, EV_FLAGS_CHANGED];
    types.iter().fold(0u64, |m, t| m | (1u64 << t))
}

/// 请求辅助功能权限：调用 AXIsProcessTrustedWithOptions({kAXTrustedCheckOptionPrompt: true})。
/// 未授权时 macOS 会弹「lockd 想要控制这台电脑」→ 用户点「打开系统设置」→ 自动跳到辅助功能页。
/// 已授权时静默返回 true。
#[allow(dead_code)]
pub fn request_permission() -> bool {
    unsafe {
        let keys: [*const c_void; 1] = [kAXTrustedCheckOptionPrompt];
        let values: [*const c_void; 1] = [kCFBooleanTrue];
        let dict = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const c_void,
        );
        if dict.is_null() {
            return false;
        }
        let trusted = AXIsProcessTrustedWithOptions(dict as *const c_void);
        CFRelease(dict as *const c_void);
        trusted
    }
}

/// 把锁状态应用到系统：锁则断开鼠标与指针的关联（指针冻结），解则恢复。
pub fn apply(state: &Shared) {
    unsafe {
        if state.is_locked() {
            CGAssociateMouseAndMouseCursorPosition(0);
        } else {
            CGAssociateMouseAndMouseCursorPosition(1);
        }
    }
}

/// tap 回调：C ABI，拿不到 Rust 引用，通过 SHARED 全局单例访问状态。
extern "C" fn tap_callback(
    _proxy: *mut c_void,
    etype: u32,
    event: CGEventRef,
    _user_info: *mut c_void,
) -> CGEventRef {
    // 系统在回调超时或用户强制输入后会临时禁用 tap —— 立刻重新启用，否则钩子就死了
    if etype == EV_TAP_DISABLED_TIMEOUT || etype == EV_TAP_DISABLED_USER_INPUT {
        crate::log("事件 tap 被系统临时禁用，重新启用");
        let tap = TAP.load(Ordering::SeqCst);
        if !tap.is_null() {
            unsafe { CGEventTapEnable(tap, true) };
        }
        return event;
    }

    let Some(state) = SHARED.get() else {
        return event;
    };

    match etype {
        EV_RIGHT_DOWN => {
            state.rbutton_down.store(true, Ordering::SeqCst);
        }
        EV_RIGHT_UP => {
            state.rbutton_down.store(false, Ordering::SeqCst);
            if let Ok(mut c) = state.clicks.lock() {
                c.clear();
            }
        }
        EV_LEFT_DOWN => {
            if state.rbutton_down.load(Ordering::SeqCst) {
                let now = Instant::now();
                let fire = {
                    let Ok(mut c) = state.clicks.lock() else {
                        return event;
                    };
                    c.retain(|t| now.duration_since(*t) <= CLICK_WINDOW);
                    c.push(now);
                    if c.len() >= 3 {
                        c.clear();
                        true
                    } else {
                        false
                    }
                };
                if fire {
                    let locked = state.toggle();
                    crate::log(&format!(
                        "触发：{}",
                        if locked { "锁定" } else { "解锁" }
                    ));
                    apply(state);
                    // 回调里不能慢慢做网络，扔给线程
                    let st = state.clone();
                    std::thread::spawn(move || broadcast_lock(&st));
                }
            }
        }
        _ => {}
    }

    // 锁定期间吞键盘，但放行并响应 Cmd+Option+Esc 作为逃生口（立即解锁）。
    // 左/右键始终放行，否则没法用右键+三击解锁。
    if state.is_locked() {
        if etype == EV_KEY_DOWN {
            let is_escape = unsafe { CGEventGetIntegerValueField(event, FIELD_KEYCODE) } == KEY_ESC;
            let flags = unsafe { CGEventGetFlags(event) };
            let cmd_opt = flags & (FLAG_MASK_COMMAND | FLAG_MASK_ALTERNATE)
                == (FLAG_MASK_COMMAND | FLAG_MASK_ALTERNATE);
            if is_escape && cmd_opt {
                let locked = state.toggle();
                crate::log(&format!(
                    "逃生解锁：Cmd+Option+Esc {}",
                    if locked { "锁定" } else { "解锁" }
                ));
                apply(state);
                let st = state.clone();
                std::thread::spawn(move || broadcast_lock(&st));
                return event; // 放行这个按键，让系统也收到
            }
        }
        if matches!(etype, EV_KEY_DOWN | EV_KEY_UP | EV_FLAGS_CHANGED) {
            return std::ptr::null_mut();
        }
        if matches!(etype, EV_MOUSE_MOVED | EV_SCROLL) {
            return std::ptr::null_mut();
        }
    }

    event
}

/// 装 tap 并进入 CFRunLoop（阻塞，永不返回）。
pub fn run(_state: Arc<Shared>) -> ! {
    unsafe {
        if !AXIsProcessTrusted() {
            crate::log(
                "没有辅助功能权限（AXIsProcessTrusted = false）。\n\
                 请到：系统设置 → 隐私与安全性 → 辅助功能，把运行 lockd 的程序勾上\n\
                 （从终端跑就勾终端，比如 Terminal.app / iTerm.app；直接双击 lockd 就勾 lockd 本体）。\n\
                 授权后必须重启 lockd 进程。",
            );
            std::process::exit(1);
        }

        // 自愈：上次如果是被强杀，关联可能还断着 —— 先无条件恢复一次
        CGAssociateMouseAndMouseCursorPosition(1);
        crate::log("启动自愈：已重置鼠标/光标关联（CGAssociate true）");

        let mask = mouse_mask() | keyboard_mask();
        let tap = CGEventTapCreate(
            HID_EVENT_TAP,
            HEAD_INSERT_EVENT_TAP,
            EVENT_TAP_OPTION_DEFAULT,
            mask,
            Some(tap_callback),
            std::ptr::null_mut(),
        );
        if tap.is_null() {
            crate::log(
                "CGEventTapCreate 失败（通常是权限没给或系统拒绝），退出。\n\
                 检查：系统设置 → 隐私与安全性 → 辅助功能 里是否有运行 lockd 的程序。",
            );
            std::process::exit(1);
        }
        TAP.store(tap, Ordering::SeqCst);

        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
        if source.is_null() {
            crate::log("CFMachPortCreateRunLoopSource 失败，退出");
            std::process::exit(1);
        }
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, true);

        crate::log("钩子安装成功（CGEventTap：鼠标 + 键盘），等待 右键+三击左键");
        CFRunLoopRun();
    }

    crate::log("事件循环结束，退出");
    std::process::exit(0);
}
